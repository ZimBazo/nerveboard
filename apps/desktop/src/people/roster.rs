use std::collections::HashMap;

use nerveboard_client::Client;
use nerveboard_core::{Member, Role};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Company,
    Team(Uuid),
}

#[derive(Clone, Copy)]
pub(super) enum Change {
    Role(Role),
    Remove,
    Transfer,
}

pub(super) enum Outcome {
    Changed(Member),
    Removed,
    Transferred {
        owner: Member,
        roster: anyhow::Result<Roster>,
    },
}

impl Scope {
    pub(super) async fn load(
        self,
        client: Client,
        workspace: Uuid,
        me: Uuid,
    ) -> anyhow::Result<Roster> {
        let (members, parent) = match self {
            Self::Company => (client.workspace_members(workspace).await?, None),
            Self::Team(id) => {
                let (team, company) = tokio::try_join!(
                    client.space_members(id),
                    client.workspace_members(workspace),
                )?;
                let roles = company.into_iter().map(|m| (m.user.id, m.role)).collect();
                (team, Some(roles))
            }
        };
        Ok(Roster::new(members, parent, me))
    }

    pub(super) async fn apply(
        self,
        client: Client,
        workspace: Uuid,
        me: Uuid,
        user: Uuid,
        change: Change,
    ) -> anyhow::Result<Outcome> {
        match (self, change) {
            (Self::Company, Change::Role(role)) => client
                .change_workspace_role(workspace, user, role)
                .await
                .map(Outcome::Changed),
            (Self::Team(id), Change::Role(role)) => client
                .change_space_role(id, user, role)
                .await
                .map(Outcome::Changed),
            (Self::Company, Change::Remove) => {
                client.remove_workspace_member(workspace, user).await?;
                Ok(Outcome::Removed)
            }
            (Self::Team(id), Change::Remove) => {
                client.remove_space_member(id, user).await?;
                Ok(Outcome::Removed)
            }
            (Self::Team(id), Change::Transfer) => {
                let owner = client.transfer_space(id, user).await?;
                // Ownership is already transferred even if the subsequent read fails.
                let roster = self.load(client, workspace, me).await;
                Ok(Outcome::Transferred { owner, roster })
            }
            (Self::Company, Change::Transfer) => {
                anyhow::bail!("Владение можно передать только в команде.")
            }
        }
    }
}

pub(super) struct Person {
    pub member: Member,
    search_key: String,
    parent: Option<Role>,
}

impl Person {
    fn new(member: Member, parent: Option<Role>) -> Self {
        let user = &member.user;
        let search_key = format!("{} {}", user.display_name, user.email).to_lowercase();
        Self {
            member,
            search_key,
            parent,
        }
    }

    pub fn viewer_only(&self) -> bool {
        self.parent == Some(Role::Viewer)
    }
}

pub(super) struct Roster {
    pub people: Vec<Person>,
    pub visible: Vec<usize>,
    pub(super) actor: Role,
    me: Uuid,
}

impl Roster {
    fn new(members: Vec<Member>, parent: Option<HashMap<Uuid, Role>>, me: Uuid) -> Self {
        let mut people: Vec<_> = members
            .into_iter()
            .map(|member| {
                // A concurrent workspace removal can leave the two responses out of sync.
                let role = parent
                    .as_ref()
                    .map(|roles| roles.get(&member.user.id).copied().unwrap_or(Role::Viewer));
                Person::new(member, role)
            })
            .collect();
        people.sort_by(|a, b| {
            (a.member.user.id != me, &a.search_key).cmp(&(b.member.user.id != me, &b.search_key))
        });
        // Navigation may predate a change to our own role. Only trust this scope's list.
        let actor = people
            .first()
            .filter(|p| p.member.user.id == me && !p.viewer_only())
            .map_or(Role::Viewer, |p| p.member.role);
        Self {
            visible: (0..people.len()).collect(),
            people,
            actor,
            me,
        }
    }

    pub fn filter(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        self.visible.clear();
        self.visible.extend(
            self.people
                .iter()
                .enumerate()
                .filter_map(|(index, person)| person.search_key.contains(&query).then_some(index)),
        );
    }

    pub fn allows(&self, person: &Person, change: Change) -> bool {
        let member = &person.member;
        if member.user.id == self.me || !self.actor.can_manage_role(member.role) {
            return false;
        }
        match change {
            Change::Remove => true,
            // Only space rows have a parent grant. A workspace viewer cannot own a space.
            Change::Transfer => {
                self.actor == Role::Owner
                    && matches!(member.role, Role::Member | Role::Admin)
                    && person.parent.is_some_and(Role::can_write)
            }
            Change::Role(role) => {
                role != member.role
                    && self.actor.can_manage_role(role)
                    && (!person.viewer_only() || !role.can_write())
            }
        }
    }

    pub fn update(&mut self, id: Uuid, member: Option<Member>, query: &str) {
        let Some(index) = self.people.iter().position(|p| p.member.user.id == id) else {
            return;
        };
        if let Some(member) = member {
            self.people[index] = Person::new(member, self.people[index].parent);
        } else {
            self.people.remove(index);
        }
        self.filter(query);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nerveboard_core::User;

    fn member(id: u128, role: Role) -> Member {
        Member {
            user: User {
                id: Uuid::from_u128(id),
                display_name: format!("Участник {id}"),
                email: format!("user{id}@example.org"),
            },
            role,
        }
    }

    #[test]
    fn transfer_requires_team_ownership_and_both_write_grants() {
        let me = Uuid::from_u128(1);
        let members = vec![
            member(1, Role::Owner),
            member(2, Role::Admin),
            member(3, Role::Member),
            member(4, Role::Viewer),
            member(5, Role::Member),
        ];
        let company = Roster::new(members.clone(), None, me);
        assert!(
            company
                .people
                .iter()
                .all(|p| !company.allows(p, Change::Transfer))
        );
        let parent = members
            .iter()
            .map(|m| {
                let role = if m.user.id == Uuid::from_u128(5) {
                    Role::Viewer
                } else {
                    Role::Member
                };
                (m.user.id, role)
            })
            .collect::<HashMap<_, _>>();
        let team = Roster::new(members.clone(), Some(parent.clone()), me);
        let eligible = team
            .people
            .iter()
            .filter(|p| team.allows(p, Change::Transfer))
            .map(|p| p.member.user.id.as_u128())
            .collect::<Vec<_>>();
        assert_eq!(eligible, [2, 3]);

        let mut refreshed = members;
        refreshed[0].role = Role::Admin;
        refreshed[1].role = Role::Owner;
        let team = Roster::new(refreshed, Some(parent), me);
        assert!(
            team.people
                .iter()
                .all(|p| !team.allows(p, Change::Transfer))
        );
        assert!(
            team.people
                .iter()
                .all(|p| !team.allows(p, Change::Role(Role::Admin)))
        );
        assert!(!team.allows(&team.people[1], Change::Remove));
        assert!(team.allows(&team.people[2], Change::Remove));
    }

    #[test]
    fn filtering_and_removal_preserve_identity_and_company_restrictions() {
        let me = Uuid::from_u128(1);
        let parent = HashMap::from([
            (me, Role::Member),
            (Uuid::from_u128(2), Role::Viewer),
            (Uuid::from_u128(3), Role::Member),
        ]);
        let mut team = Roster::new(
            vec![
                member(3, Role::Viewer),
                member(1, Role::Admin),
                member(2, Role::Viewer),
            ],
            Some(parent),
            me,
        );
        team.filter(" УЧАСТНИК 2 ");
        let viewer = &team.people[team.visible[0]];
        assert!(!team.allows(viewer, Change::Role(Role::Member)));
        assert!(team.allows(viewer, Change::Remove));
        team.update(viewer.member.user.id, None, "Участник 2");
        assert!(team.visible.is_empty());
        team.filter("USER3@");
        let other = &team.people[team.visible[0]];
        assert!(team.allows(other, Change::Role(Role::Member)));
        assert!(!team.allows(other, Change::Role(Role::Admin)));
    }
}
