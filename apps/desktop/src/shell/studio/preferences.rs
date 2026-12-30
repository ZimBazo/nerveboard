use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::PathBuf,
};

use anyhow::Context as _;
use gpui::{Context, Task, Window};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use super::{Agenda, Desktop, Section, State, cover::Cover, widgets::Widgets};
use crate::profile::Profile;

const COVER: &str = "studio-cover-v1";
const WIDGETS: &str = "studio-widgets-v1";

// Separate files let either preference change without overwriting the other,
// including when a read of the other file failed.
#[derive(Clone, PartialEq)]
pub(super) struct StudioFiles {
    profile: String,
    space: Uuid,
    #[cfg(test)]
    root: Option<PathBuf>,
}

impl StudioFiles {
    fn path(&self, directory: &str) -> anyhow::Result<PathBuf> {
        #[cfg(not(test))]
        let root = crate::identity::data_dir()?;
        #[cfg(test)]
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Missing test profile"))?;
        Ok(root
            .join(directory)
            .join(&self.profile)
            .join(format!("{}.json", self.space)))
    }

    fn read<T: DeserializeOwned + Default>(&self, directory: &str) -> anyhow::Result<T> {
        let file = match File::open(self.path(directory)?) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
            Err(e) => return Err(e.into()),
        };
        let mut data = Vec::new();
        file.take(64).read_to_end(&mut data)?;
        anyhow::ensure!(data.len() < 64, "Invalid Studio preference");
        Ok(serde_json::from_slice(&data)?)
    }

    fn save(&self, directory: &str, value: &impl Serialize) -> anyhow::Result<()> {
        let path = self.path(directory)?;
        let dir = path.parent().context("Missing Studio directory")?;
        fs::create_dir_all(dir)?;
        let mut next = tempfile::NamedTempFile::new_in(dir)?;
        next.write_all(&serde_json::to_vec(value)?)?;
        next.as_file().sync_all()?;
        next.persist(path)?;
        Ok(())
    }
}

#[derive(Clone)]
pub(super) enum Change {
    Cover(Cover),
    Widgets(Widgets),
}

#[derive(Default)]
pub(super) struct Preferences {
    pub(super) cover: Cover,
    widgets: Widgets,
    pub(super) cover_error: Option<&'static str>,
    pub(super) widgets_error: Option<&'static str>,
    pub(super) loading: Option<Task<()>>,
    writes: VecDeque<Change>,
}

impl Preferences {
    // Toggle against the newest selection even if its write is still in progress.
    // When the last write fails, the last successfully saved selection reappears.
    pub(super) fn widgets(&self) -> &Widgets {
        self.writes
            .iter()
            .rev()
            .find_map(|change| match change {
                Change::Widgets(widgets) => Some(widgets),
                Change::Cover(_) => None,
            })
            .unwrap_or(&self.widgets)
    }

    fn finish_write(&mut self, saved: bool, agenda: &mut Agenda) {
        match self.writes.pop_front() {
            Some(Change::Cover(cover)) if saved => {
                self.cover = cover;
                self.cover_error = None;
            }
            Some(Change::Cover(_)) => {
                self.cover_error = Some(
                    "Не удалось сохранить обложку. Проверьте доступ к папке данных и выберите фон ещё раз.",
                );
            }
            Some(Change::Widgets(widgets)) if saved => {
                self.widgets = widgets;
                agenda.apply_widgets(&self.widgets);
                self.widgets_error = None;
            }
            Some(Change::Widgets(_)) => {
                // A later pending change may itself fail. Only a committed
                // hidden week can invalidate the user's day selection.
                agenda.apply_widgets(&self.widgets);
                self.widgets_error = Some(
                    "Не удалось сохранить виджеты. Проверьте доступ к папке данных и повторите выбор.",
                );
            }
            None => {}
        }
    }
}

impl Desktop {
    pub(super) fn studio_files(&self) -> Option<StudioFiles> {
        Some(StudioFiles {
            profile: Profile::new(self.client.as_ref()?.server_url(), self.user.as_ref()?.id).0,
            space: self.space.as_ref()?.id,
            #[cfg(test)]
            root: self.test_data_dir.clone(),
        })
    }

    pub(super) fn load_studio_preferences(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.studio.state, State::Closed) || self.studio.preferences.loading.is_some()
        {
            return;
        }
        let Some(files) = self.studio_files() else {
            return;
        };
        let source = files.clone();
        let job = self.runtime.spawn_blocking(move || {
            (
                source.read::<Cover>(COVER).ok(),
                source.read::<Widgets>(WIDGETS).ok(),
            )
        });
        self.studio.preferences.loading = Some(cx.spawn(async move |view, cx| {
            let (cover, widgets) = job.await.unwrap_or_default();
            let _ = view.update(cx, |app, cx| {
                if app.studio_files().as_ref() != Some(&files) {
                    return;
                }
                let prefs = &mut app.studio.preferences;
                prefs.loading = None;
                prefs.cover_error = cover
                    .is_none()
                    .then_some("Не удалось прочитать обложку. Выберите фон заново.");
                prefs.cover = cover.unwrap_or_default();
                prefs.widgets_error = widgets
                    .is_none()
                    .then_some("Не удалось прочитать настройки виджетов. Выберите виджеты заново.");
                prefs.widgets = widgets.unwrap_or_default();
                app.studio.agenda.apply_widgets(&prefs.widgets);
                cx.notify();
            });
        }));
    }

    pub(super) fn can_customize_studio(&self) -> bool {
        self.section == Section::Studio
            && matches!(self.studio.state, State::Ready(_))
            && self.studio.preferences.loading.is_none()
            && (!self.busy || !self.studio.preferences.writes.is_empty())
    }

    pub(super) fn save_studio_preference(
        &mut self,
        files: &StudioFiles,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_customize_studio() || self.studio_files().as_ref() != Some(files) {
            return;
        }
        let writes = &mut self.studio.preferences.writes;
        writes.push_back(change);
        if writes.len() == 1 {
            self.write_next_preference(files.clone(), window, cx);
        }
        cx.notify();
    }

    fn write_next_preference(
        &mut self,
        files: StudioFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(change) = self.studio.preferences.writes.front().cloned() else {
            return;
        };
        let target = files.clone();
        // Keep navigation and logout serialized with all pending choices. Only
        // one atomic replacement is in flight, even across the two menus.
        self.request(
            window,
            cx,
            async move {
                Ok(tokio::task::spawn_blocking(move || match change {
                    Change::Cover(cover) => target.save(COVER, &cover),
                    Change::Widgets(widgets) => target.save(WIDGETS, &widgets),
                })
                .await
                .is_ok_and(|result| result.is_ok()))
            },
            move |app, saved, window, cx| {
                if app.studio_files().as_ref() == Some(&files) {
                    app.studio
                        .preferences
                        .finish_write(saved, &mut app.studio.agenda);
                    app.write_next_preference(files, window, cx);
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::widgets::Widget;
    use super::{
        Agenda, COVER, Change, Cover, Preferences, Profile, StudioFiles, Uuid, WIDGETS, Widgets, fs,
    };

    #[test]
    fn preferences_are_scoped_by_server_user_and_space_and_survive_reopening() {
        let data = tempfile::tempdir().unwrap();
        let location = |server, user, space| StudioFiles {
            profile: Profile::new(server, user).0,
            space,
            root: Some(data.path().to_path_buf()),
        };
        let user = Uuid::now_v7();
        let space = Uuid::now_v7();
        let server = "https://first.example";
        let original = location(server, user, space);
        assert_eq!(original.read::<Cover>(COVER).unwrap(), Cover::Spectrum);
        assert!(!original.path(COVER).unwrap().exists());
        original.save(COVER, &Cover::Prism).unwrap();
        let visible = Widgets::default().toggled(Widget::Dates).unwrap();
        assert_eq!(
            original.read::<Widgets>(WIDGETS).unwrap(),
            Widgets::default()
        );
        assert!(!original.path(WIDGETS).unwrap().exists());
        original.save(WIDGETS, &visible).unwrap();
        for other in [
            location("https://second.example", user, space),
            location(server, Uuid::now_v7(), space),
            location(server, user, Uuid::now_v7()),
        ] {
            assert_eq!(other.read::<Cover>(COVER).unwrap(), Cover::Spectrum);
            assert_eq!(other.read::<Widgets>(WIDGETS).unwrap(), Widgets::default());
            other.save(COVER, &Cover::Silver).unwrap();
            other.save(WIDGETS, &Widgets::default()).unwrap();
            assert_eq!(other.read::<Cover>(COVER).unwrap(), Cover::Silver);
        }
        assert_eq!(
            location(server, user, space).read::<Cover>(COVER).unwrap(),
            Cover::Prism
        );
        for cover in [Cover::None, Cover::Spectrum] {
            original.save(COVER, &cover).unwrap();
            assert_eq!(
                location(server, user, space).read::<Cover>(COVER).unwrap(),
                cover
            );
            assert_eq!(
                location(server, user, space)
                    .read::<Widgets>(WIDGETS)
                    .unwrap(),
                visible
            );
        }
    }

    #[test]
    fn invalid_cover_is_not_rewritten_until_a_choice_is_made() {
        let data = tempfile::tempdir().unwrap();
        let file = StudioFiles {
            profile: Profile::new("https://test.example", Uuid::now_v7()).0,
            space: Uuid::now_v7(),
            root: Some(data.path().to_path_buf()),
        };
        let path = file.path(COVER).unwrap();
        fs::create_dir_all(&path).unwrap();
        assert!(file.save(COVER, &Cover::Silver).is_err());
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        for bytes in [b"\"unknown\"".as_slice(), b"{", &[b' '; 128], &[255]] {
            fs::write(&path, bytes).unwrap();
            assert!(file.read::<Cover>(COVER).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        file.save(COVER, &Cover::Spectrum).unwrap();
        assert_eq!(file.read::<Cover>(COVER).unwrap(), Cover::Spectrum);
    }

    #[test]
    fn invalid_widget_files_are_preserved_when_changing_the_cover() {
        let data = tempfile::tempdir().unwrap();
        let files = StudioFiles {
            profile: Profile::new("https://test.example", Uuid::now_v7()).0,
            space: Uuid::now_v7(),
            root: Some(data.path().to_path_buf()),
        };
        let path = files.path(WIDGETS).unwrap();
        fs::create_dir_all(&path).unwrap();
        assert!(files.save(WIDGETS, &Widgets::default()).is_err());
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        for bytes in [
            b"[]".as_slice(),
            br#"["unknown"]"#,
            b"{",
            &[b' '; 128],
            &[255],
        ] {
            fs::write(&path, bytes).unwrap();
            assert!(files.read::<Widgets>(WIDGETS).is_err());
            files.save(COVER, &Cover::Silver).unwrap();
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        files.save(WIDGETS, &Widgets::default()).unwrap();
        assert_eq!(files.read::<Widgets>(WIDGETS).unwrap(), Widgets::default());
        assert_eq!(files.read::<Cover>(COVER).unwrap(), Cover::Silver);
    }

    #[test]
    fn queued_choices_advance_in_order_and_only_saved_changes_clear_the_day() {
        let mut prefs = Preferences::default();
        let mut agenda = Agenda::default();
        let selected = Some("2027-01-01".parse().unwrap());
        agenda.selected = selected;
        let no_week = prefs.widgets().toggled(Widget::Dates).unwrap();
        prefs.writes.push_back(Change::Widgets(no_week.clone()));
        let no_load = prefs.widgets().toggled(Widget::Load).unwrap();
        prefs.writes.push_back(Change::Widgets(no_load.clone()));
        prefs.finish_write(false, &mut agenda);
        assert_eq!(prefs.widgets(), &no_load);
        assert_eq!(agenda.selected, selected);
        prefs.finish_write(false, &mut agenda);
        assert!(prefs.widgets_error.is_some());
        assert_eq!(prefs.widgets(), &Widgets::default());
        assert_eq!(agenda.selected, selected);

        prefs.writes.push_back(Change::Widgets(no_week.clone()));
        prefs.writes.push_back(Change::Cover(Cover::Prism));
        let restored = prefs.widgets().toggled(Widget::Dates).unwrap();
        assert_eq!(restored, Widgets::default());
        prefs.writes.push_back(Change::Widgets(restored.clone()));
        prefs.finish_write(true, &mut agenda);
        assert!(prefs.widgets_error.is_none());
        assert_eq!(agenda.selected, None);
        assert_eq!(prefs.widgets(), &restored);
        prefs.finish_write(true, &mut agenda);
        assert_eq!(prefs.cover, Cover::Prism);
        prefs.finish_write(false, &mut agenda);
        assert!(prefs.writes.is_empty());
        assert_eq!(prefs.widgets(), &no_week);
        assert!(prefs.widgets_error.is_some());
        assert_eq!(agenda.selected, None);
    }
}
