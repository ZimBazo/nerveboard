use gpui::{Anchor, App, ClickEvent, SharedString, Window, prelude::*, px};
use gpui_kit::component::{
    Icon, Sizable, WindowExt,
    button::{Button, ButtonVariant, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use nerveboard_core::Role;
use uuid::Uuid;

use super::roster::Outcome;
use super::{Change, IconName, People, Person, Roster, Scope, Status, role_label};

#[derive(Clone, Copy)]
struct Edit {
    scope: Scope,
    user: Uuid,
    current: Role,
    change: Change,
}

impl Edit {
    fn effect(self) -> &'static str {
        match (self.scope, self.change) {
            (_, Change::Transfer) => {
                "Вы станете администратором этой команды. Передать владение другому участнику сможет только новый владелец."
            }
            (Scope::Company, Change::Remove) => {
                "Пользователь потеряет доступ к компании и всем её командам. При повторном добавлении доступ к командам придётся выдать заново."
            }
            (Scope::Team(_), Change::Remove) => {
                "Пользователь потеряет доступ только к этой команде. Доступ к компании и другим командам сохранится."
            }
            (Scope::Company, Change::Role(Role::Viewer)) => {
                "Во всех командах компании у пользователя останется только чтение. Повышение роли в компании не вернёт прежние права в командах."
            }
            (Scope::Company, Change::Role(Role::Admin)) => {
                "Пользователь сможет создавать команды и управлять участниками и читателями компании. Роли в командах останутся прежними."
            }
            (Scope::Company, Change::Role(Role::Member)) if self.current == Role::Admin => {
                "Пользователь больше не сможет создавать команды и управлять участниками компании. Роли в командах останутся прежними."
            }
            (Scope::Company, Change::Role(Role::Member)) => {
                "Теперь пользователю можно выдать права на редактирование в командах. Роли в самих командах нужно менять отдельно."
            }
            (Scope::Team(_), Change::Role(Role::Admin)) => {
                "Пользователь сможет редактировать материалы и управлять участниками и читателями этой команды."
            }
            (Scope::Team(_), Change::Role(Role::Member)) => {
                "Пользователь сможет редактировать материалы этой команды, но не управлять её участниками."
            }
            (Scope::Team(_), Change::Role(Role::Viewer)) => {
                "В этой команде пользователь сможет только просматривать материалы."
            }
            (_, Change::Role(Role::Owner)) => unreachable!("ownership is not an assignable role"),
        }
    }
}

impl People {
    pub(super) fn menu(
        &self,
        roster: &Roster,
        person: &Person,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let scope = self.scope;
        let user = person.member.user.id;
        let current = person.member.role;
        let transfer = roster.allows(person, Change::Transfer);
        let roles = [Role::Admin, Role::Member, Role::Viewer]
            .into_iter()
            .filter(|&role| roster.allows(person, Change::Role(role)))
            .collect::<Vec<_>>();
        let remove = match scope {
            Scope::Company => "Удалить из компании…",
            Scope::Team(_) => "Удалить из команды…",
        };
        let view = cx.weak_entity();
        Button::new(SharedString::from(format!("people-actions-{user}")))
            .small()
            .ghost()
            .icon(Icon::new(IconName::Ellipsis))
            .tooltip("Управление доступом")
            .accessibility_label(format!(
                "Управление доступом для {}",
                person.member.user.email
            ))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                let select = |change| {
                    let edit = Edit {
                        scope,
                        user,
                        current,
                        change,
                    };
                    let view = view.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        let _ = view.update(cx, |_, cx| {
                            // Let the menu return focus before the dialog takes it.
                            cx.defer_in(window, move |this, window, cx| {
                                this.confirm(edit, window, cx)
                            });
                        });
                    }
                };
                menu = menu.min_w(px(224.));
                if roles.is_empty() {
                    menu = menu.label("Роль ограничена компанией");
                } else {
                    menu = menu.label("Изменить роль");
                    for &role in &roles {
                        menu = menu.item(
                            PopupMenuItem::new(role_label(role))
                                .on_click(select(Change::Role(role))),
                        );
                    }
                }
                if transfer {
                    menu = menu.separator().item(
                        PopupMenuItem::new("Передать владение командой…")
                            .on_click(select(Change::Transfer)),
                    );
                }
                menu.separator().item(
                    PopupMenuItem::new(remove)
                        .danger()
                        .on_click(select(Change::Remove)),
                )
            })
    }

    fn target(&self, edit: Edit) -> Option<&Person> {
        if self.busy() || self.scope != edit.scope {
            return None;
        }
        let roster = self.roster.as_ref()?;
        roster.people.iter().find(|person| {
            person.member.user.id == edit.user
                && person.member.role == edit.current
                && roster.allows(person, edit.change)
        })
    }

    fn confirm(&self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(person) = self.target(edit) else {
            return;
        };
        let user = &person.member.user;
        let area = match self.scope {
            Scope::Company => "Компания",
            Scope::Team(_) => "Команда",
        };
        let (title, action, variant) = match edit.change {
            Change::Transfer => (
                "Передать владение командой?".to_owned(),
                "Передать владение",
                ButtonVariant::Primary,
            ),
            Change::Remove => (
                match self.scope {
                    Scope::Company => "Удалить из компании?".to_owned(),
                    Scope::Team(_) => "Удалить из команды?".to_owned(),
                },
                "Удалить",
                ButtonVariant::Danger,
            ),
            Change::Role(role) => (
                format!(
                    "Изменить роль с «{}» на «{}»?",
                    role_label(edit.current),
                    role_label(role)
                ),
                "Изменить роль",
                ButtonVariant::Primary,
            ),
        };
        let mut contact = format!("{} · {}", user.display_name, user.email);
        if matches!(edit.change, Change::Transfer) {
            contact = format!("{contact} (новый владелец)");
        }
        let description = format!("{contact}\n{area} «{}»\n\n{}", self.name(), edit.effect());
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .confirm()
                .centered()
                .width(px(488.))
                .title(title.clone())
                .description(description.clone())
                .cancel_text("Отмена")
                .ok_text(action)
                .ok_variant(variant)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.save(edit, cx));
                    true
                })
        });
    }

    fn save(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let Some(person) = self.target(edit) else {
            return;
        };
        let email = person.member.user.email.clone();
        self.request(
            Status::Saving(edit.user, edit.change),
            edit.scope.apply(
                self.client.clone(),
                self.workspace.id,
                self.me,
                edit.user,
                edit.change,
            ),
            cx,
            move |this, outcome, cx| {
                let (member, message) = match outcome {
                    Outcome::Transferred { owner, roster } => {
                        let message = format!("Владение командой передано {}.", owner.user.email);
                        this.status = match roster {
                            Ok(roster) => {
                                this.set_roster(roster, cx);
                                Status::Success(message)
                            }
                            Err(_) => {
                                // The transfer already committed, including our demotion.
                                this.update_team_role(Role::Admin, cx);
                                this.roster = None;
                                Status::Error(format!(
                                    "{message} Не удалось обновить список участников."
                                ))
                            }
                        };
                        return;
                    }
                    Outcome::Changed(member) => {
                        let role = role_label(member.role);
                        (
                            Some(member),
                            format!("Для {email} назначена роль «{role}»."),
                        )
                    }
                    Outcome::Removed => {
                        let text = match edit.scope {
                            Scope::Company => {
                                format!("Для {email} закрыт доступ к компании и всем её командам.")
                            }
                            Scope::Team(_) => format!("Для {email} закрыт доступ к команде."),
                        };
                        (None, text)
                    }
                };
                if let Some(roster) = &mut this.roster {
                    roster.update(edit.user, member, &this.search.read(cx).value());
                }
                this.status = Status::Success(message);
            },
        );
    }
}
