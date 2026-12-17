mod actions;
mod roster;

use std::ops::Range;

use gpui::{
    Div, Entity, FontWeight, ScrollStrategy, SharedString, UniformListScrollHandle, Window, div,
    prelude::*, px, rems, uniform_list,
};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable,
        avatar::Avatar,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::Scrollbar,
        spinner::Spinner,
        tooltip::Tooltip,
        v_flex,
    },
};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, Role, Space, User, Workspace};
use tokio::runtime::Handle;
use uuid::Uuid;

use self::roster::{Change, Person, Roster, Scope};
use crate::ui::role_label;

pub(crate) struct AccessDenied;
impl gpui::EventEmitter<AccessDenied> for People {}

pub(crate) struct TeamRoleChanged {
    pub id: Uuid,
    pub role: Role,
}

impl gpui::EventEmitter<TeamRoleChanged> for People {}

pub(crate) struct People {
    client: Client,
    workspace: Workspace,
    space: Option<Space>,
    me: Uuid,
    runtime: Handle,
    scope: Scope,
    roster: Option<Roster>,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    status: Status,
}

enum Status {
    Ready,
    Loading,
    Saving(Uuid, Change),
    Success(String),
    Error(String),
}

impl People {
    pub(crate) fn new(
        client: Client,
        workspace: Workspace,
        space: Option<Space>,
        me: User,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Имя или почта"));
        cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(roster) = &mut this.roster {
                    roster.filter(&input.read(cx).value());
                }
                this.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            client,
            space: space.filter(|s| s.workspace_id == workspace.id),
            workspace,
            me: me.id,
            runtime,
            scope: Scope::Company,
            roster: None,
            search,
            scroll: UniformListScrollHandle::new(),
            status: Status::Ready,
        };
        this.load(Scope::Company, cx);
        this
    }

    fn name(&self) -> &str {
        match (&self.scope, &self.space) {
            (Scope::Team(_), Some(space)) => &space.name,
            _ => &self.workspace.name,
        }
    }

    fn busy(&self) -> bool {
        matches!(self.status, Status::Loading | Status::Saving(..))
    }

    // Only one request may change this view at a time, including a scope switch.
    fn request<T: Send + 'static>(
        &mut self,
        status: Status,
        request: impl Future<Output = anyhow::Result<T>> + Send + 'static,
        cx: &mut Context<Self>,
        success: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        self.status = status;
        let job = self.runtime.spawn(request);
        cx.spawn(async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update(cx, |this, cx| {
                match result {
                    Ok(value) => success(this, value, cx),
                    Err(error) => {
                        this.failed(&error);
                        if error
                            .downcast_ref::<ApiError>()
                            .is_some_and(|api| api.code == "forbidden")
                        {
                            cx.emit(AccessDenied);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn failed(&mut self, error: &anyhow::Error) {
        let code = error
            .downcast_ref::<ApiError>()
            .map(|api| api.code.as_str());
        // A lost response may mean the transfer committed and we no longer own this team.
        if matches!(
            self.status,
            Status::Loading | Status::Saving(_, Change::Transfer)
        ) || matches!(code, Some("unauthorized" | "forbidden" | "not_found"))
        {
            self.roster = None;
        }
        let action = match self.status {
            Status::Loading => "загрузить участников",
            Status::Saving(_, Change::Transfer) => "подтвердить передачу владения",
            Status::Saving(_, Change::Remove) => "подтвердить удаление участника",
            _ => "подтвердить изменение роли",
        };
        let reason = match code {
            Some("space_owner") => {
                "Участник владеет командой. Сначала он должен передать владение в списке команды. Все роли сохранены."
            }
            Some("unauthorized") => "Сеанс завершён. Войдите заново.",
            Some("forbidden") => "Недостаточно прав. Обновите список участников.",
            Some("not_found") => "Участник или список больше недоступен. Обновите список.",
            Some(_) => "Сервер отклонил запрос. Обновите список.",
            None => "Проверьте подключение к серверу и обновите список.",
        };
        self.status = Status::Error(format!("Не удалось {action}. {reason}"));
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load(self.scope, cx);
    }

    fn update_team_role(&mut self, role: Role, cx: &mut Context<Self>) {
        if let Scope::Team(id) = self.scope
            && let Some(space) = &mut self.space
            && space.id == id
            && space.role != role
        {
            space.role = role;
            cx.emit(TeamRoleChanged { id, role });
        }
    }

    fn set_roster(&mut self, mut roster: Roster, cx: &mut Context<Self>) {
        self.update_team_role(roster.actor, cx);
        roster.filter(&self.search.read(cx).value());
        self.roster = Some(roster);
    }

    fn load(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if self.scope != scope {
            self.scope = scope;
            self.roster = None;
            self.scroll = UniformListScrollHandle::new();
        }
        self.request(
            Status::Loading,
            scope.load(self.client.clone(), self.workspace.id, self.me),
            cx,
            |this, roster, cx| {
                this.set_roster(roster, cx);
                this.status = Status::Ready;
            },
        );
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let team = self.space.as_ref().map(|space| Scope::Team(space.id));
        let company = self.scope == Scope::Company;
        h_flex()
            .w_full()
            .flex_none()
            .gap_1()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("people-company")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Building2))
                    .label("Компания")
                    .selected(company)
                    .disabled(self.busy())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.scope != Scope::Company {
                            this.load(Scope::Company, cx);
                        }
                    })),
            )
            .child(
                Button::new("people-team")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Users))
                    .label("Команда")
                    .selected(!company)
                    .disabled(team.is_none() || self.busy())
                    .when(team.is_none(), |button| {
                        button.tooltip("Сначала выберите команду")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(scope) = team
                            && scope != this.scope
                        {
                            this.load(scope, cx);
                        }
                    })),
            )
            .child(div().flex_1())
            .child(
                div().w(px(248.)).min_w_0().child(
                    Input::new(&self.search)
                        .id("people-search")
                        .small()
                        .prefix(Icon::new(IconName::Search).small())
                        .cleanable(true)
                        .aria_label("Поиск участников по имени или почте"),
                ),
            )
            .child(
                Button::new("people-refresh")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::RefreshCw))
                    .tooltip("Обновить список участников")
                    .accessibility_label("Обновить список участников")
                    .loading(matches!(self.status, Status::Loading))
                    .disabled(self.busy())
                    .on_click(cx.listener(|this, _, _, cx| this.load(this.scope, cx))),
            )
    }

    fn heading(&self, roster: &Roster, cx: &Context<Self>) -> Div {
        let name = self.name().to_owned();
        let count = if roster.visible.len() == roster.people.len() {
            format!("Участники · {}", roster.people.len())
        } else {
            format!(
                "Найдено {} из {}",
                roster.visible.len(),
                roster.people.len()
            )
        };
        h_flex()
            .flex_none()
            .px_5()
            .pt_5()
            .pb_3()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(
                        div()
                            .id("people-scope")
                            .truncate()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone())
                            .tooltip(move |window, cx| {
                                Tooltip::new(name.clone()).build(window, cx)
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(cx.theme().muted_foreground)
                            .child(count),
                    ),
            )
            .child(
                div()
                    .w(rems(11.))
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .child(match self.scope {
                        Scope::Company => "Роль в компании",
                        Scope::Team(_) => "Роль в команде",
                    }),
            )
            .child(div().w_8().flex_none())
    }

    fn row(&self, roster: &Roster, person: &Person, cx: &Context<Self>) -> Div {
        let user = &person.member.user;
        let display = format!("{}\n{}", user.display_name, user.email);
        let hover = cx.theme().muted.opacity(0.5);
        let muted = cx.theme().muted_foreground;
        let saving = matches!(self.status, Status::Saving(id, _) if id == user.id);
        let editable = roster.allows(person, Change::Remove);
        h_flex()
            .w_full()
            .h(rems(4.))
            .px_5()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.65))
            .hover(move |row| row.bg(hover))
            .child(
                Avatar::new()
                    .name(user.display_name.clone())
                    .with_size(px(34.)),
            )
            .child(
                v_flex()
                    .id(SharedString::from(format!("people-contact-{}", user.id)))
                    .flex_1()
                    .min_w_0()
                    .tooltip(move |window, cx| Tooltip::new(display.clone()).build(window, cx))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(user.display_name.clone()),
                            )
                            .when(user.id == self.me, |row| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .text_color(cx.theme().primary)
                                        .child("Вы"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(user.email.clone()),
                    ),
            )
            .child(
                v_flex()
                    .w(rems(11.))
                    .flex_none()
                    .child(role_label(person.member.role))
                    .when(editable && person.viewer_only(), |role| {
                        role.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child("Читатель в компании"),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_8()
                    .flex_none()
                    .justify_center()
                    .when(saving, |slot| slot.child(Spinner::new().small()))
                    .when(editable && !self.busy(), |slot| {
                        slot.child(self.menu(roster, person, cx))
                    }),
            )
    }

    fn list(&self, len: usize, cx: &Context<Self>) -> Div {
        let rows = uniform_list(
            "people-list",
            len,
            cx.processor(|this, range: Range<usize>, _, cx| {
                let Some(roster) = &this.roster else {
                    return Vec::new();
                };
                range
                    .map(|i| this.row(roster, &roster.people[roster.visible[i]], cx))
                    .collect()
            }),
        )
        .size_full()
        .track_scroll(&self.scroll);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(rows)
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(Scrollbar::width())
                    .child(Scrollbar::vertical(&self.scroll).viewport_from_layout()),
            )
    }

    fn notice(&self, cx: &Context<Self>) -> Option<Div> {
        let (message, icon, color) = match &self.status {
            Status::Success(text) => (text, IconName::CircleCheck, cx.theme().success),
            Status::Error(text) => (text, IconName::CircleAlert, cx.theme().danger),
            _ => return None,
        };
        Some(
            h_flex()
                .flex_none()
                .gap_2()
                .px_5()
                .py_2()
                .bg(color.opacity(0.08))
                .child(Icon::new(icon).small().text_color(color))
                .child(div().flex_1().min_w_0().child(message.clone()))
                .when(self.roster.is_none(), |bar| {
                    bar.child(
                        Button::new("people-retry")
                            .small()
                            .label("Повторить")
                            .on_click(cx.listener(|this, _, _, cx| this.load(this.scope, cx))),
                    )
                })
                .when(self.roster.is_some(), |bar| {
                    bar.child(
                        Button::new("people-dismiss")
                            .small()
                            .ghost()
                            .accessibility_label("Закрыть сообщение")
                            .icon(Icon::new(IconName::X))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.status = Status::Ready;
                                cx.notify();
                            })),
                    )
                }),
        )
    }
}

impl Render for People {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex()
            .w_full()
            .max_w(px(980.))
            .flex_1()
            .min_h_0()
            .children(self.notice(cx));
        let empty = h_flex()
            .flex_1()
            .justify_center()
            .gap_2()
            .text_color(cx.theme().muted_foreground);
        if let Some(roster) = &self.roster {
            body = body.child(self.heading(roster, cx));
            if roster.visible.is_empty() {
                body = body.child(empty.child(if roster.people.is_empty() {
                    "В списке пока нет участников."
                } else {
                    "Участники не найдены. Попробуйте другое имя или адрес почты."
                }));
            } else {
                body = body.child(self.list(roster.visible.len(), cx));
            }
        } else if matches!(self.status, Status::Loading) {
            body = body.child(empty.child(Spinner::new()).child("Загрузка участников…"));
        }
        v_flex()
            .size_full()
            .items_center()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.toolbar(cx))
            .child(body)
    }
}
