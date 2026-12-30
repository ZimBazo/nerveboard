use std::{
    cell::OnceCell,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::PathBuf,
    sync::{Arc, LazyLock},
};

use anyhow::Context as _;
use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Disableable, Selectable, Side,
        button::{Button, ButtonVariants},
        menu::{PopupMenu, PopupMenuItem},
    },
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Desktop, Section, State};
use crate::{profile::Profile, ui::*};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Cover {
    #[default]
    Spectrum,
    Prism,
    Silver,
    None,
}

impl Cover {
    fn name(self) -> &'static str {
        match self {
            Self::Spectrum => "Спектр",
            Self::Prism => "Призма",
            Self::Silver => "Серебро",
            Self::None => "Без фона",
        }
    }

    // Static light variants of studioBackground() in the V7 prototype.
    pub(super) fn image(self) -> Option<Arc<Image>> {
        fn png(data: &[u8]) -> Arc<Image> {
            Arc::new(Image::from_bytes(ImageFormat::Png, data.to_vec()))
        }
        static SPECTRUM: LazyLock<Arc<Image>> =
            LazyLock::new(|| png(include_bytes!("spectrum.png")));
        static PRISM: LazyLock<Arc<Image>> = LazyLock::new(|| png(include_bytes!("prism.png")));
        static SILVER: LazyLock<Arc<Image>> = LazyLock::new(|| png(include_bytes!("silver.png")));
        match self {
            Self::Spectrum => Some(SPECTRUM.clone()),
            Self::Prism => Some(PRISM.clone()),
            Self::Silver => Some(SILVER.clone()),
            Self::None => None,
        }
    }

    fn sample(self) -> Div {
        let sample = row()
            .justify_center()
            .w(px(44.))
            .h(px(26.))
            .rounded(px(5.))
            .overflow_hidden()
            .bg(rgb(PAPER))
            .border_1()
            .border_color(rgb(LINE));
        match self.image() {
            Some(cover) => sample.child(img(cover).size_full().object_fit(ObjectFit::Cover)),
            None => sample.child(icon(Glyph::Slash, 18.)),
        }
    }
}

// One file per space: writing a cover never replaces another space's preference.
#[derive(Clone, PartialEq)]
struct CoverFile {
    profile: String,
    space: Uuid,
    #[cfg(test)]
    root: Option<PathBuf>,
}

impl CoverFile {
    fn path(&self) -> anyhow::Result<PathBuf> {
        #[cfg(not(test))]
        let root = crate::identity::data_dir()?;
        #[cfg(test)]
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Missing test profile"))?;
        Ok(root
            .join("studio-cover-v1")
            .join(&self.profile)
            .join(format!("{}.json", self.space)))
    }

    fn read(&self) -> anyhow::Result<Cover> {
        let file = match File::open(self.path()?) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Cover::default()),
            Err(e) => return Err(e.into()),
        };
        let mut data = Vec::new();
        file.take(64).read_to_end(&mut data)?;
        anyhow::ensure!(data.len() < 64, "Invalid cover preference");
        Ok(serde_json::from_slice(&data)?)
    }

    fn save(&self, cover: Cover) -> anyhow::Result<()> {
        let path = self.path()?;
        let dir = path.parent().context("Missing cover directory")?;
        fs::create_dir_all(dir)?;
        let mut next = tempfile::NamedTempFile::new_in(dir)?;
        next.write_all(&serde_json::to_vec(&cover)?)?;
        next.as_file().sync_all()?;
        next.persist(path)?;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct CoverPicker {
    pub(super) current: Cover,
    pub(super) menu: Option<Entity<PopupMenu>>,
    pub(super) error: Option<&'static str>,
    loading: Option<Task<()>>,
    trigger: OnceCell<FocusHandle>,
}

impl Desktop {
    fn cover_file(&self) -> Option<CoverFile> {
        Some(CoverFile {
            profile: Profile::new(self.client.as_ref()?.server_url(), self.user.as_ref()?.id).0,
            space: self.space.as_ref()?.id,
            #[cfg(test)]
            root: self.test_data_dir.clone(),
        })
    }

    pub(super) fn load_studio_cover(&mut self, cx: &mut Context<Self>) {
        // Network refreshes keep the current cover. Changing space drops this read task.
        if !matches!(self.studio.state, State::Closed) || self.studio.cover.loading.is_some() {
            return;
        }
        let Some(file) = self.cover_file() else {
            return;
        };
        let source = file.clone();
        let job = self.runtime.spawn_blocking(move || source.read());
        self.studio.cover.loading = Some(cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |app, cx| {
                if app.cover_file().as_ref() != Some(&file) {
                    return;
                }
                let picker = &mut app.studio.cover;
                picker.loading = None;
                match result {
                    Ok(Ok(cover)) => {
                        picker.current = cover;
                        picker.error = None;
                    }
                    _ => {
                        picker.current = Cover::default();
                        picker.error = Some("Не удалось прочитать обложку. Выберите фон заново.");
                    }
                }
                cx.notify();
            });
        }));
    }

    fn save_studio_cover(
        &mut self,
        file: &CoverFile,
        cover: Cover,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy
            || self.section != Section::Studio
            || self.cover_file().as_ref() != Some(file)
            || self.studio.cover.menu.is_none()
            || self.studio.cover.loading.is_some()
        {
            return;
        }
        let file = file.clone();
        let target = file.clone();
        // Serialize the atomic replacement with navigation, including logout and re-entry.
        self.request(
            window,
            cx,
            async move { Ok(tokio::task::spawn_blocking(move || target.save(cover)).await?) },
            move |app, result, _, _| {
                if app.cover_file().as_ref() != Some(&file) {
                    return;
                }
                let picker = &mut app.studio.cover;
                if result.is_ok() {
                    picker.current = cover;
                    picker.error = None;
                } else {
                    picker.error = Some("Не удалось сохранить обложку. Проверьте доступ к папке данных и выберите фон ещё раз.");
                }
            },
        );
    }

    pub(super) fn studio_cover_button(&self, cx: &Context<Self>) -> Div {
        let picker = &self.studio.cover;
        let open = picker.menu.is_some();
        let label = format!("Обложка Студии · {}", picker.current.name());
        column()
            .flex_none()
            .relative()
            .child(
                Button::new("studio-cover")
                    .ghost()
                    .icon(icon(Glyph::Palette, 18.))
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .track_focus(picker.trigger.get_or_init(|| cx.focus_handle()))
                    .aria_expanded(open)
                    .open(open)
                    .disabled(
                        self.busy
                            || picker.loading.is_some()
                            || !matches!(self.studio.state, State::Ready(_)),
                    )
                    .when(!open, |button| {
                        button.on_click(
                            cx.listener(|app, _, window, cx| app.open_cover_menu(window, cx)),
                        )
                    }),
            )
            .when_some(picker.menu.clone(), |this, menu| {
                let popup = anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu);
                this.child(
                    div()
                        .absolute()
                        .top_full()
                        .right_0()
                        .mt_1()
                        .size_0()
                        .child(deferred(popup)),
                )
            })
    }

    fn open_cover_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = &self.studio.cover;
        let (Some(trigger), Some(file)) = (picker.trigger.get(), self.cover_file()) else {
            return;
        };
        let items = [
            ("studio-cover-spectrum", Cover::Spectrum),
            ("studio-cover-prism", Cover::Prism),
            ("studio-cover-silver", Cover::Silver),
            ("studio-cover-none", Cover::None),
        ]
        .map(|(id, cover)| {
            let file = file.clone();
            let selected = cover == picker.current;
            PopupMenuItem::element(move |_, _| {
                row()
                    .id(id)
                    .test_support()
                    .aria_label(cover.name())
                    .aria_selected(selected)
                    .flex_1()
                    .gap_3()
                    .py_2()
                    .child(cover.sample())
                    .child(cover.name())
            })
            .accessibility_label(cover.name())
            .checked(selected)
            .on_click(cx.listener(move |app, _, window, cx| {
                app.save_studio_cover(&file, cover, window, cx)
            }))
        });
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            let menu = menu
                .action_context(trigger.clone())
                .accessibility_label("Обложка Студии")
                .label("Обложка Студии")
                .check_side(Side::Right)
                .min_w(px(222.));
            items.into_iter().fold(menu, PopupMenu::item)
        });
        cx.subscribe(&menu, |app, source, _: &DismissEvent, cx| {
            if app.studio.cover.menu.as_ref() == Some(&source) {
                app.studio.cover.menu = None;
                cx.notify();
            }
        })
        .detach();
        window.focus(&menu.focus_handle(cx), cx);
        self.studio.cover.menu = Some(menu);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Cover, CoverFile, Profile, Uuid, fs};

    #[test]
    fn cover_is_scoped_by_server_user_and_space_and_survives_reopening() {
        let data = tempfile::tempdir().unwrap();
        let location = |server, user, space| CoverFile {
            profile: Profile::new(server, user).0,
            space,
            root: Some(data.path().to_path_buf()),
        };
        let user = Uuid::now_v7();
        let space = Uuid::now_v7();
        let server = "https://first.example";
        let original = location(server, user, space);
        assert_eq!(original.read().unwrap(), Cover::Spectrum);
        assert!(!original.path().unwrap().exists());
        original.save(Cover::Prism).unwrap();
        for other in [
            location("https://second.example", user, space),
            location(server, Uuid::now_v7(), space),
            location(server, user, Uuid::now_v7()),
        ] {
            assert_eq!(other.read().unwrap(), Cover::Spectrum);
            other.save(Cover::Silver).unwrap();
            assert_eq!(other.read().unwrap(), Cover::Silver);
        }
        assert_eq!(location(server, user, space).read().unwrap(), Cover::Prism);
        for cover in [Cover::None, Cover::Spectrum] {
            original.save(cover).unwrap();
            assert_eq!(location(server, user, space).read().unwrap(), cover);
        }
    }

    #[test]
    fn invalid_cover_is_not_rewritten_until_a_choice_is_made() {
        let data = tempfile::tempdir().unwrap();
        let file = CoverFile {
            profile: Profile::new("https://test.example", Uuid::now_v7()).0,
            space: Uuid::now_v7(),
            root: Some(data.path().to_path_buf()),
        };
        let path = file.path().unwrap();
        fs::create_dir_all(&path).unwrap();
        assert!(file.save(Cover::Silver).is_err());
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        for bytes in [b"\"unknown\"".as_slice(), b"{", &[b' '; 128], &[255]] {
            fs::write(&path, bytes).unwrap();
            assert!(file.read().is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        file.save(Cover::Spectrum).unwrap();
        assert_eq!(file.read().unwrap(), Cover::Spectrum);
    }
}
