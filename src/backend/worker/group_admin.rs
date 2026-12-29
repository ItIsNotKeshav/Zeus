//! Running a group from its info panel: the invite link, adding people, the
//! group's permissions, and making members admins or removing them.
//!
//! Each request goes to whatsapp-rust's `groups()` on a task of its own and
//! comes back as `Command::GroupManaged`; `group_managed` files what WhatsApp
//! accepted, never before, and bumps `settings_generation` so metadata asked
//! for earlier cannot undo it. A refusal re-asks the metadata, so the panel
//! stops offering what we may no longer do. The invite link is a secret:
//! it is never logged and never stored.

use super::*;
use crate::backend::{GroupAnswer, MemberAnswer};
use crate::group_admin::{
    Added, Failure, HistoryShare, InviteLink, MemberChange, Permission, Refusal,
};
use crate::model::{GroupEvent, GroupSettings};
use whatsapp_rust::{
    GroupError, GroupHistoryShareOutcome, GroupHistorySkipReason, GroupMetadata, MemberAddMode,
    MemberLinkMode, MemberShareHistoryMode, MembershipApprovalMode, ParticipantChangeResponse,
};

/// How many of the group's newest archived messages are offered when sharing
/// its history; whatsapp-rust keeps the newest that WhatsApp's limits allow.
const MAX_SHARE_HISTORY_CANDIDATES: usize = 100;

impl Worker {
    /// The archived group, when it is one we are in.
    fn managed_group(&self, chat: &str) -> Option<Chat> {
        self.archive
            .chat(chat)
            .ok()
            .flatten()
            .filter(|row| row.is_group() && !row.left)
    }

    /// The client and the group's JID, or why the request cannot go out.
    fn group_link(&self, chat: &str) -> Result<(Arc<Client>, Jid), Failure> {
        let jid = Self::jid_of(chat).ok_or(Failure::Failed)?;
        let client = self.client.clone().ok_or(Failure::Offline)?;
        Ok((client, jid))
    }

    /// Asks WhatsApp for the group's invite link, or revokes it for a new
    /// one when `reset` (admins only).
    pub(super) fn group_invite_link(&mut self, chat: ChatId, reset: bool) {
        let allowed = self.managed_group(&chat).is_some_and(|row| {
            if reset {
                row.can_manage_group()
            } else {
                row.can_share_invite_link()
            }
        });
        let link = if allowed {
            self.group_link(&chat)
        } else {
            Err(Failure::Refused)
        };
        let (client, jid) = match link {
            Ok(link) => link,
            Err(failure) => {
                return self.group_managed(
                    chat,
                    GroupAnswer::Link {
                        reset,
                        result: Err(failure),
                    },
                );
            }
        };
        let commands = self.commands.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let result = match client.groups().get_invite_link(jid, reset).await {
                // Only WhatsApp's own links are taken; nothing else is shown.
                Ok(link) => InviteLink::new(link).ok_or(Failure::Failed),
                Err(error) => Err(failure_of(&error)),
            };
            let _ = commands.send(Command::GroupManaged {
                chat,
                answer: GroupAnswer::Link { reset, result },
            });
            waker.wake();
        });
    }

    /// Adds `members` to the group, optionally sharing recent archived group
    /// messages with them via WhatsApp's group-history protocol. Ourselves and
    /// anyone already in it are left out.
    pub(super) fn add_group_members(
        &mut self,
        chat: ChatId,
        members: Vec<ChatId>,
        share_history: bool,
    ) {
        let Some(row) = self.managed_group(&chat).filter(Chat::can_add_members) else {
            return self.group_managed(
                chat,
                GroupAnswer::Added {
                    result: Err(Failure::Refused),
                    history: None,
                },
            );
        };
        let mut picked: Vec<ChatId> = Vec::new();
        for member in members {
            let member = self.canonical_id(&member);
            if !self.is_me(&member)
                && !row.participants.contains(&member)
                && !picked.contains(&member)
            {
                picked.push(member);
            }
        }
        let jids: Vec<Jid> = picked.iter().filter_map(|id| Self::jid_of(id)).collect();
        if jids.is_empty() {
            return self.group_managed(
                chat,
                GroupAnswer::Added {
                    result: Ok(Vec::new()),
                    history: None,
                },
            );
        }
        let (client, jid) = match self.group_link(&chat) {
            Ok(link) => link,
            Err(failure) => {
                return self.group_managed(
                    chat,
                    GroupAnswer::Added {
                        result: Err(failure),
                        history: None,
                    },
                );
            }
        };
        // A disappearing message must not outlive its timer in someone
        // else's copy, so such groups add people without their history.
        let disappearing = share_history && row.disappearing_timer().is_some();
        let share_history = share_history && !disappearing;
        let history_messages = if share_history {
            self.recent_group_history(&chat, &jid.to_string())
        } else {
            Vec::new()
        };
        log::info!(
            "adding {} people to a group (sharing history: {share_history}, {} candidates)",
            jids.len(),
            history_messages.len()
        );
        self.emit(Event::GroupSaving {
            chat: chat.clone(),
            saving: true,
        });
        let lids = self.lid_to_pn.clone();
        let commands = self.commands.clone();
        let waker = self.waker.clone();
        let group = jid.clone();
        tokio::spawn(async move {
            let (result, history) = if share_history {
                match client
                    .groups()
                    .add_participants_with_history(jid, &jids, &jids, &history_messages)
                    .await
                {
                    Ok(added) => {
                        let mut shared = history_share(&added.history_share);
                        // WhatsApp only takes the messages along with an add
                        // in a group that shared some before. In any other,
                        // a new one above all, they go once people are in.
                        if shared == Some(HistoryShare::TurnedOff) {
                            shared = share_after_join(&client, &group, &jids, &history_messages)
                                .await
                                .or(shared);
                        }
                        (Ok(member_answers(&added.participants, &lids)), shared)
                    }
                    Err(error) => (Err(failure_of(&error)), None),
                }
            } else {
                let result = client
                    .groups()
                    .add_participants(jid, &jids)
                    .await
                    .map(|answers| member_answers(&answers, &lids))
                    .map_err(|error| failure_of(&error));
                (result, disappearing.then_some(HistoryShare::Disappearing))
            };
            let _ = commands.send(Command::GroupManaged {
                chat,
                answer: GroupAnswer::Added { result, history },
            });
            waker.wake();
        });
    }

    /// The group's newest archived text messages as WhatsApp history records,
    /// for whatsapp-rust to pick from when sharing them with new members.
    /// Only plain text that reached the server is offered: everything else
    /// is left out, as WhatsApp does.
    fn recent_group_history(&self, chat: &str, group: &str) -> Vec<wa::WebMessageInfo> {
        let rows = match self
            .archive
            .recent_raw_messages(chat, MAX_SHARE_HISTORY_CANDIDATES)
        {
            Ok(rows) => rows,
            Err(error) => {
                log::warn!("could not read a group's recent messages: {error:#}");
                return Vec::new();
            }
        };
        rows.into_iter()
            .filter_map(|row| history_record(group, row))
            .collect()
    }

    /// Changes one of the group's permissions, for its admins.
    pub(super) fn set_group_permission(
        &mut self,
        chat: ChatId,
        permission: Permission,
        members: bool,
    ) {
        let allowed = self
            .managed_group(&chat)
            .is_some_and(|row| row.can_manage_group());
        let link = if allowed {
            self.group_link(&chat)
        } else {
            Err(Failure::Refused)
        };
        let (client, jid) = match link {
            Ok(link) => link,
            Err(failure) => {
                return self.group_managed(
                    chat,
                    GroupAnswer::Permission {
                        permission,
                        members,
                        result: Err(failure),
                    },
                );
            }
        };
        log::info!("changing a group permission ({})", permission.kind());
        self.emit(Event::GroupSaving {
            chat: chat.clone(),
            saving: true,
        });
        let commands = self.commands.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let groups = client.groups();
            let result = match permission {
                Permission::EditInfo => groups.set_locked(jid, !members).await,
                Permission::SendMessages => groups.set_announce(jid, !members).await,
                Permission::AddMembers => groups.set_member_add_mode(jid, add_mode(members)).await,
                Permission::ApproveMembers => {
                    groups
                        .set_membership_approval(jid, approval_mode(members))
                        .await
                }
            }
            .map_err(|error| failure_of(&error));
            let _ = commands.send(Command::GroupManaged {
                chat,
                answer: GroupAnswer::Permission {
                    permission,
                    members,
                    result,
                },
            });
            waker.wake();
        });
    }

    /// Sends a member who joined lately the group's recent messages.
    fn share_history_with(&mut self, chat: ChatId, member: ChatId) {
        let row = self.managed_group(&chat).filter(|row| {
            row.can_share_history() && !self.is_me(&member) && row.participants.contains(&member)
        });
        let answer = |result| GroupAnswer::HistoryShared {
            member: member.clone(),
            result,
        };
        let Some(row) = row else {
            return self.group_managed(chat, answer(HistoryShare::NotAllowed));
        };
        if row.disappearing_timer().is_some() {
            return self.group_managed(chat, answer(HistoryShare::Disappearing));
        }
        let (Ok((client, jid)), Some(target)) = (self.group_link(&chat), Self::jid_of(&member))
        else {
            return self.group_managed(chat, answer(HistoryShare::Failed));
        };
        let messages = self.recent_group_history(&chat, &jid.to_string());
        log::info!(
            "sharing a group's history with a member ({} candidates)",
            messages.len()
        );
        self.emit(Event::GroupSaving {
            chat: chat.clone(),
            saving: true,
        });
        let commands = self.commands.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let result = share_after_join(&client, &jid, &[target], &messages)
                .await
                .unwrap_or(HistoryShare::TooLate);
            let _ = commands.send(Command::GroupManaged {
                chat,
                answer: GroupAnswer::HistoryShared { member, result },
            });
            waker.wake();
        });
    }

    /// Makes a member an admin, dismisses one, or removes them, or shares
    /// the group's recent messages with them.
    pub(super) fn change_group_member(
        &mut self,
        chat: ChatId,
        member: ChatId,
        change: MemberChange,
    ) {
        let member = self.canonical_id(&member);
        if change == MemberChange::ShareHistory {
            return self.share_history_with(chat, member);
        }
        let allowed = self.managed_group(&chat).is_some_and(|row| {
            row.can_manage_group()
                && !self.is_me(&member)
                && !row.is_group_creator(&member)
                && row.participants.contains(&member)
        });
        let link = if allowed {
            self.group_link(&chat)
        } else {
            Err(Failure::Refused)
        };
        let (client, jid, target) = match link.and_then(|(client, jid)| {
            Self::jid_of(&member)
                .map(|target| (client, jid, target))
                .ok_or(Failure::Failed)
        }) {
            Ok(link) => link,
            Err(failure) => {
                return self.group_managed(
                    chat,
                    GroupAnswer::Member {
                        member,
                        change,
                        result: Err(failure),
                    },
                );
            }
        };
        log::info!("changing a group member ({})", change.kind());
        self.emit(Event::GroupSaving {
            chat: chat.clone(),
            saving: true,
        });
        let lids = self.lid_to_pn.clone();
        let commands = self.commands.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let groups = client.groups();
            let targets = [target];
            let result = match change {
                MemberChange::Promote => groups.promote_participants(jid, &targets).await,
                MemberChange::Demote => groups.demote_participants(jid, &targets).await,
                MemberChange::Remove => groups.remove_participants(jid, &targets).await,
                // `share_history_with` took it above.
                MemberChange::ShareHistory => Ok(Vec::new()),
            }
            .map(|answers| member_answers(&answers, &lids))
            .map_err(|error| failure_of(&error));
            let _ = commands.send(Command::GroupManaged {
                chat,
                answer: GroupAnswer::Member {
                    member,
                    change,
                    result,
                },
            });
            waker.wake();
        });
    }

    /// Sets, edits, or clears (`None`) our own group-specific member tag
    /// through whatsapp-rust's `groups().update_member_label`.
    pub(super) fn set_member_tag(&mut self, chat: ChatId, tag: Option<String>) {
        let tag = match tag {
            None => None,
            Some(raw) => match crate::group_admin::validate_member_tag(&raw) {
                Ok(valid) => valid,
                Err(_) => {
                    return self.group_managed(
                        chat,
                        GroupAnswer::MemberTag {
                            tag: Some(raw),
                            updated_at: 0,
                            result: Err(Failure::Failed),
                        },
                    );
                }
            },
        };
        let ours: Vec<&str> = [self.me_pn.as_deref(), self.me_lid.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let Some(row) = self
            .managed_group(&chat)
            .filter(|row| row.can_edit_member_tag(&ours))
        else {
            return self.group_managed(
                chat,
                GroupAnswer::MemberTag {
                    tag,
                    updated_at: 0,
                    result: Err(Failure::Refused),
                },
            );
        };
        if row.own_member_tag(&ours) == tag.as_deref() {
            return self.emit(Event::MemberTagSaved {
                chat,
                tag,
                result: Ok(()),
            });
        }
        let (client, jid) = match self.group_link(&chat) {
            Ok(link) => link,
            Err(failure) => {
                return self.group_managed(
                    chat,
                    GroupAnswer::MemberTag {
                        tag,
                        updated_at: 0,
                        result: Err(failure),
                    },
                );
            }
        };
        log::info!(
            "{} a group member tag",
            if tag.is_some() {
                "updating"
            } else {
                "clearing"
            }
        );
        let label = tag.clone().unwrap_or_default();
        let updated_at = crate::util::now();
        let commands = self.commands.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let result = client
                .groups()
                .update_member_label(jid, label)
                .await
                .map_err(|error| failure_of(&error));
            let _ = commands.send(Command::GroupManaged {
                chat,
                answer: GroupAnswer::MemberTag {
                    tag,
                    updated_at,
                    result,
                },
            });
            waker.wake();
        });
    }

    /// Files what WhatsApp accepted and tells the window.
    pub(super) fn group_managed(&mut self, chat: ChatId, answer: GroupAnswer) {
        if !matches!(
            answer,
            GroupAnswer::Link { .. } | GroupAnswer::MemberTag { .. }
        ) {
            self.emit(Event::GroupSaving {
                chat: chat.clone(),
                saving: false,
            });
        }
        let refused = match &answer {
            GroupAnswer::Link { result, .. } => result.as_ref().err().copied(),
            GroupAnswer::Added { result, .. } => result.as_ref().err().copied(),
            GroupAnswer::Permission { result, .. } => result.as_ref().err().copied(),
            GroupAnswer::Member { result, .. } => result.as_ref().err().copied(),
            GroupAnswer::MemberTag { result, .. } => result.as_ref().err().copied(),
            GroupAnswer::HistoryShared { .. } => None,
        };
        if let Some(failure) = refused {
            log::warn!("a group change did not happen ({})", failure.kind());
            if failure == Failure::Refused && ChatKind::from_id(&chat) == ChatKind::Group {
                // Our rights changed without our knowing: learn them, so the
                // panel stops offering what WhatsApp refuses.
                self.request_group_info(&chat, true);
            }
        }
        match answer {
            GroupAnswer::Link { reset, result } => {
                self.emit(Event::GroupInviteLink {
                    chat,
                    reset,
                    result,
                });
            }
            GroupAnswer::Added { result, history } => {
                let result = result.map(|answers| Added {
                    history,
                    ..self.members_added(&chat, answers)
                });
                if let Ok(added) = &result
                    && !added.added.is_empty()
                {
                    if matches!(history, Some(HistoryShare::Shared(_))) {
                        self.our_group_notice(
                            &chat,
                            GroupEvent::SharedHistory,
                            added.added.clone(),
                        );
                    }
                    // Who may still be sent the recent messages.
                    self.request_group_info(&chat, true);
                }
                self.emit(Event::GroupMembersAdded { chat, result });
            }
            GroupAnswer::HistoryShared { member, result } => {
                if matches!(result, HistoryShare::Shared(_)) {
                    self.newcomer_told(&chat, &member);
                    self.our_group_notice(&chat, GroupEvent::SharedHistory, vec![member]);
                } else {
                    // The panel stops offering what WhatsApp refuses.
                    self.request_group_info(&chat, true);
                }
                self.emit(Event::GroupHistoryShared(result));
            }
            GroupAnswer::Permission {
                permission,
                members,
                result,
            } => {
                if result.is_ok() {
                    self.permission_set(&chat, permission, members);
                }
                self.emit(Event::GroupPermissionSaved {
                    chat,
                    permission,
                    result,
                });
            }
            GroupAnswer::Member {
                member,
                change,
                result,
            } => {
                let answered = result.is_ok();
                let result = result.and_then(|answers| {
                    // The answer names the one person asked about.
                    match answers.iter().find_map(|answer| answer.error.as_deref()) {
                        Some(code) => Err(code
                            .parse()
                            .map(Failure::from_code)
                            .unwrap_or(Failure::Failed)),
                        None => Ok(()),
                    }
                });
                match result {
                    Ok(()) => self.member_changed(&chat, &member, change),
                    // A refusal for the person, in an answer that came back.
                    Err(failure) if answered => {
                        log::warn!("a member change was refused ({})", failure.kind());
                        if failure == Failure::Refused {
                            self.request_group_info(&chat, true);
                        }
                    }
                    Err(_) => {}
                }
                self.emit(Event::GroupMemberChanged {
                    chat,
                    member,
                    change,
                    result,
                });
            }
            GroupAnswer::MemberTag {
                tag,
                updated_at,
                result,
            } => {
                let result =
                    result.and_then(|()| self.member_tag_saved(&chat, tag.as_deref(), updated_at));
                self.emit(Event::MemberTagSaved { chat, tag, result });
            }
        }
    }

    /// Files the people WhatsApp added and says who it would not add.
    fn members_added(&mut self, chat: &str, answers: Vec<MemberAnswer>) -> Added {
        let mut added = Vec::new();
        let mut refused = Vec::new();
        let new: Vec<String> = answers
            .iter()
            .filter(|answer| answer.error.is_none())
            .map(|answer| answer.id.clone())
            .collect();
        for answer in answers {
            match answer.error.as_deref() {
                // 409: already in the group, which is what was asked.
                None | Some("409") => added.push(answer.id),
                Some(code) => refused.push((answer.id, Refusal::from_code(code))),
            }
        }
        log::info!(
            "added {} people to a group; {} were refused",
            added.len(),
            refused.len()
        );
        if !added.is_empty()
            && let Some(row) = self.managed_group(chat)
        {
            let mut participants = row.participants;
            for id in &added {
                if !participants.contains(id) {
                    participants.push(id.clone());
                }
            }
            self.bump_settings(chat);
            let _ = self.archive.set_participants(chat, &participants);
            self.our_group_notice(chat, GroupEvent::Added, new);
            self.emit_chat(chat);
        }
        Added {
            chat: chat.to_owned(),
            added,
            refused,
            history: None,
        }
    }

    /// Files a permission WhatsApp accepted.
    fn permission_set(&mut self, chat: &str, permission: Permission, members: bool) {
        let Some(row) = self.managed_group(chat) else {
            return;
        };
        self.bump_settings(chat);
        if permission == Permission::EditInfo {
            let _ = self.archive.set_info_locked(chat, !members);
        } else {
            let mut settings = row.group_settings.unwrap_or_default();
            match permission {
                Permission::SendMessages => settings.announce = !members,
                Permission::AddMembers => settings.members_add = members,
                Permission::ApproveMembers => settings.approval = members,
                Permission::EditInfo => {}
            }
            let _ = self.archive.set_group_settings(chat, &settings);
        }
        self.emit_chat(chat);
    }

    /// WhatsApp shares a group's recent messages with someone once.
    fn newcomer_told(&mut self, chat: &str, member: &str) {
        let Some(mut settings) = self.managed_group(chat).and_then(|row| row.group_settings) else {
            return;
        };
        self.bump_settings(chat);
        settings.newcomers.retain(|(id, _)| id != member);
        let _ = self.archive.set_group_settings(chat, &settings);
        self.emit_chat(chat);
    }

    /// Files a member change WhatsApp accepted.
    fn member_changed(&mut self, chat: &str, member: &str, change: MemberChange) {
        let Some(row) = self.managed_group(chat) else {
            return;
        };
        self.bump_settings(chat);
        let mut settings = row.group_settings.unwrap_or_default();
        match change {
            MemberChange::Promote => {
                if !settings.admins.iter().any(|id| id == member) {
                    settings.admins.push(member.to_owned());
                }
            }
            MemberChange::Demote => settings.admins.retain(|id| id != member),
            MemberChange::ShareHistory => {}
            MemberChange::Remove => {
                settings.admins.retain(|id| id != member);
                settings.newcomers.retain(|(id, _)| id != member);
                let participants: Vec<String> = row
                    .participants
                    .into_iter()
                    .filter(|id| id != member)
                    .collect();
                let _ = self.archive.set_participants(chat, &participants);
            }
        }
        let _ = self.archive.set_group_settings(chat, &settings);
        if change == MemberChange::Remove {
            self.our_group_notice(chat, GroupEvent::Removed, vec![member.to_owned()]);
        }
        self.emit_chat(chat);
    }

    fn bump_settings(&mut self, chat: &str) {
        *self.settings_generation.entry(chat.to_owned()).or_default() += 1;
    }

    /// Files our own member tag once WhatsApp accepts it. If the local archive
    /// write fails, refreshes group metadata to repair and surfaces the error
    /// instead of reporting success against stale local state.
    fn member_tag_saved(
        &mut self,
        chat: &str,
        tag: Option<&str>,
        updated_at: i64,
    ) -> Result<(), Failure> {
        let me = self.me();
        let at = if updated_at > 0 {
            updated_at
        } else {
            crate::util::now()
        };
        match self.archive.apply_member_tag_live(chat, &me, tag, at) {
            Ok(changed) => {
                if changed {
                    self.emit_chat(chat);
                }
                Ok(())
            }
            Err(error) => {
                log::warn!("could not save accepted group member tag locally: {error}");
                if ChatKind::from_id(chat) == ChatKind::Group {
                    self.request_group_info(chat, true);
                }
                Err(Failure::Failed)
            }
        }
    }
}

fn participant_canonical_id(
    participant: &whatsapp_rust::GroupParticipant,
    lids: &HashMap<String, String>,
) -> String {
    participant
        .phone_number
        .as_ref()
        .map(|jid| new_group::canonical_jid(jid, lids))
        .unwrap_or_else(|| new_group::canonical_jid(&participant.jid, lids))
}

/// A group's permissions and admins from its metadata, members under
/// canonical chat ids. Only an explicit "all members" lets members add
/// people or share the link: WhatsApp's default is admins only.
pub(super) fn settings_of(
    metadata: &GroupMetadata,
    lids: &HashMap<String, String>,
) -> GroupSettings {
    let mut settings = GroupSettings {
        announce: metadata.is_announcement,
        members_add: metadata.member_add_mode == Some(MemberAddMode::AllMemberAdd),
        approval: metadata.membership_approval,
        members_share_link: metadata.member_link_mode == Some(MemberLinkMode::AllMemberLink),
        members_share_history: metadata.member_share_history_mode
            == Some(MemberShareHistoryMode::AllMemberShare),
        member_tags_enabled: metadata.participant_label_enabled,
        ..GroupSettings::default()
    };
    let since = crate::util::now() - crate::group_admin::NEWCOMER_SECS;
    for participant in &metadata.participants {
        // Someone who joined lately and was not sent the recent messages.
        let joined = participant
            .details
            .as_ref()
            .filter(|details| details.group_history_sent != Some(true))
            .and_then(|details| i64::try_from(details.join_time?).ok())
            .filter(|joined| *joined >= since);
        let label = participant
            .details
            .as_ref()
            .and_then(|details| details.participant_label.as_deref())
            .map(str::trim)
            .filter(|text| !text.is_empty());
        if joined.is_none() && label.is_none() && !participant.is_admin() {
            continue;
        }
        let id = participant_canonical_id(participant, lids);
        if let Some(joined) = joined {
            settings.newcomers.push((id.clone(), joined));
        }
        if let Some(label) = label {
            settings.member_tags.insert(id.clone(), label.to_owned());
        }
        if !participant.is_admin() {
            continue;
        }
        if participant.is_super_admin() {
            settings.super_admins.push(id.clone());
        }
        settings.admins.push(id);
    }
    settings
}

/// Extracts timestamped participant label observations (sets and explicit
/// clears) from `GroupMetadata`. Participants whose metadata carries neither
/// `participant_label` nor `participant_label_mtime` are omitted so absent
/// server attributes do not erase E2EE member tags.
pub(super) fn member_tag_updates_of(
    metadata: &GroupMetadata,
    lids: &HashMap<String, String>,
) -> Vec<crate::archive::MemberTagUpdate> {
    let mut updates = Vec::new();
    for participant in &metadata.participants {
        let Some(details) = participant.details.as_ref() else {
            continue;
        };
        let raw_label = details.participant_label.as_deref();
        let mtime = details.participant_label_mtime;
        if raw_label.is_none() && mtime.is_none() {
            continue;
        }
        let tag = raw_label
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let updated_at = mtime
            .and_then(|ts| i64::try_from(ts).ok())
            .map(seconds)
            .unwrap_or(0);
        updates.push(crate::archive::MemberTagUpdate {
            member: participant_canonical_id(participant, lids),
            tag,
            updated_at,
        });
    }
    updates
}

/// WhatsApp's per-person answers, under canonical chat ids.
fn member_answers(
    answers: &[ParticipantChangeResponse],
    lids: &HashMap<String, String>,
) -> Vec<MemberAnswer> {
    answers
        .iter()
        .map(|answer| {
            member_answer(
                &answer.jid,
                answer.phone_number.as_ref(),
                answer.error.clone(),
                lids,
            )
        })
        .collect()
}

/// One person's answer, under their phone number when it is known.
fn member_answer(
    jid: &Jid,
    phone: Option<&Jid>,
    error: Option<String>,
    lids: &HashMap<String, String>,
) -> MemberAnswer {
    MemberAnswer {
        id: phone
            .map(|jid| new_group::canonical_jid(jid, lids))
            .unwrap_or_else(|| new_group::canonical_jid(jid, lids)),
        error,
    }
}

fn add_mode(members: bool) -> MemberAddMode {
    if members {
        MemberAddMode::AllMemberAdd
    } else {
        MemberAddMode::AdminAdd
    }
}

fn approval_mode(on: bool) -> MembershipApprovalMode {
    if on {
        MembershipApprovalMode::On
    } else {
        MembershipApprovalMode::Off
    }
}

/// What a failed group request comes to, in the window's terms.
fn failure_of(error: &GroupError) -> Failure {
    match error {
        GroupError::Iq(iq) => iq_failure(iq),
        // `update_member_label` sends through `send_message_impl` and wraps its
        // `SendError` in `GroupError::Internal`.
        GroupError::Internal(source) => source
            .downcast_ref::<whatsapp_rust::SendError>()
            .map(send_failure)
            .or_else(|| {
                source
                    .downcast_ref::<whatsapp_rust::ClientError>()
                    .map(client_failure)
            })
            .or_else(|| {
                source
                    .downcast_ref::<whatsapp_rust::IqError>()
                    .map(iq_failure)
            })
            .unwrap_or(Failure::Failed),
        _ => Failure::Failed,
    }
}

fn iq_failure(error: &whatsapp_rust::IqError) -> Failure {
    use whatsapp_rust::IqError;
    match error {
        IqError::Timeout => Failure::Timeout,
        IqError::NotConnected
        | IqError::Disconnected(_)
        | IqError::Socket(_)
        | IqError::ClientState(_)
        | IqError::InternalChannelClosed => Failure::Offline,
        IqError::ServerError { code, .. } => Failure::from_code(*code),
        _ => Failure::Failed,
    }
}

fn client_failure(error: &whatsapp_rust::ClientError) -> Failure {
    use whatsapp_rust::ClientError;
    match error {
        ClientError::NotConnected
        | ClientError::NotLoggedIn
        | ClientError::Socket(_)
        | ClientError::EncryptSend(_)
        | ClientError::StaleConnectionGeneration => Failure::Offline,
        ClientError::Iq(iq) => iq_failure(iq),
        _ => Failure::Failed,
    }
}

fn send_failure(error: &whatsapp_rust::SendError) -> Failure {
    use whatsapp_rust::SendError;
    match error {
        SendError::NotLoggedIn => Failure::Offline,
        SendError::Iq(iq) => iq_failure(iq),
        SendError::Client(client) => client_failure(client),
        _ => Failure::Failed,
    }
}

/// One archived message as a history record, when it is plain text that
/// reached WhatsApp's server. Only the text and the message secret are kept;
/// whatsapp-rust refuses records that carry anything more.
fn history_record(group: &str, row: crate::archive::RawHistoryRow) -> Option<wa::WebMessageInfo> {
    use wa::web_message_info::Status;
    let status = match (row.from_me, row.status) {
        (false, _) => Status::DELIVERY_ACK,
        (true, Delivery::Sent) => Status::SERVER_ACK,
        (true, Delivery::Delivered) => Status::DELIVERY_ACK,
        (true, Delivery::Read) => Status::READ,
        (true, Delivery::Played) => Status::PLAYED,
        (true, Delivery::None | Delivery::Pending | Delivery::Failed) => return None,
    };
    let message = wa::Message::decode_from_slice(&row.raw).ok()?;
    let text = message
        .conversation
        .clone()
        .or_else(|| {
            message
                .extended_text_message
                .as_option()
                .and_then(|extended| extended.text.clone())
        })
        .filter(|text| !text.is_empty())?;
    let secret = message
        .message_context_info
        .as_option()
        .and_then(|context| context.message_secret.clone());
    let mut content = wa::Message::default();
    content.conversation = Some(text);
    if let Some(secret) = secret {
        let mut context = wa::MessageContextInfo::default();
        context.message_secret = Some(secret);
        content.message_context_info = MessageField::some(context);
    }
    let mut key = wa::MessageKey::default();
    key.remote_jid = Some(group.to_owned());
    key.from_me = Some(row.from_me);
    key.id = Some(row.id);
    key.participant = Some(row.sender.clone());
    let mut record = wa::WebMessageInfo::default();
    record.key = MessageField::some(key);
    record.message = MessageField::some(content);
    record.message_timestamp = u64::try_from(row.timestamp).ok();
    record.status = Some(status);
    record.participant = Some(row.sender);
    Some(record)
}

/// Sends recent messages to people who are in the group already. `None` when
/// WhatsApp no longer allows it for any of them.
async fn share_after_join(
    client: &Client,
    group: &Jid,
    members: &[Jid],
    messages: &[wa::WebMessageInfo],
) -> Option<HistoryShare> {
    match client
        .groups()
        .share_group_history_with_members(group.clone(), members, messages)
        .await
    {
        Ok(outcome) => history_share(&outcome),
        Err(error) => {
            log::warn!(
                "group history could not be shared after the join ({})",
                failure_of(&error).kind()
            );
            Some(HistoryShare::Failed)
        }
    }
}

/// What to tell the user about sharing the group's history, if anything.
fn history_share(outcome: &GroupHistoryShareOutcome) -> Option<HistoryShare> {
    match outcome {
        GroupHistoryShareOutcome::NotRequested => None,
        GroupHistoryShareOutcome::Shared { message_count, .. } => {
            Some(HistoryShare::Shared(*message_count))
        }
        GroupHistoryShareOutcome::Skipped(reason) => match reason {
            // Nobody new to share with: the add said why already.
            GroupHistorySkipReason::NoOptedInSuccessfulRecipients => None,
            GroupHistorySkipReason::SharingDisabled => Some(HistoryShare::TurnedOff),
            GroupHistorySkipReason::SenderNotAuthorized => Some(HistoryShare::NotAllowed),
            GroupHistorySkipReason::UnsupportedGroup => Some(HistoryShare::Unsupported),
            GroupHistorySkipReason::NoEligibleMessages => Some(HistoryShare::NothingToShare),
            other => {
                log::warn!("group history was not shared: {other:?}");
                Some(HistoryShare::Failed)
            }
        },
        other => {
            log::warn!(
                "group history could not be shared: {}",
                history_failure(other)
            );
            Some(HistoryShare::Failed)
        }
    }
}

/// The failure's kind for the log, without its retry token or message ids.
fn history_failure(outcome: &GroupHistoryShareOutcome) -> &'static str {
    match outcome {
        GroupHistoryShareOutcome::PreparationFailed { .. } => "preparation failed",
        GroupHistoryShareOutcome::UploadFailed { .. } => "upload failed",
        GroupHistoryShareOutcome::BundleNotSent { .. } => "bundle not sent",
        GroupHistoryShareOutcome::BundleRejected { .. } => "bundle rejected",
        GroupHistoryShareOutcome::BundleRetryableRejection { .. } => "bundle rejected, retryable",
        GroupHistoryShareOutcome::BundleIndeterminate { .. } => "no acknowledgement",
        GroupHistoryShareOutcome::BundlePartialFanout { .. } => "some devices missed",
        GroupHistoryShareOutcome::NoticeNotSent { .. } => "notice not sent",
        GroupHistoryShareOutcome::NoticeRejected { .. } => "notice rejected",
        GroupHistoryShareOutcome::NoticeRetryableRejection { .. } => "notice rejected, retryable",
        GroupHistoryShareOutcome::NoticeIndeterminate { .. } => "no notice acknowledgement",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::{GroupParticipant, ParticipantType};

    const GROUP: &str = "120363000000000001@g.us";
    const ME: &str = "15550000000@s.whatsapp.net";
    const ADA: &str = "15550000001@s.whatsapp.net";
    const GRACE: &str = "15550000002@s.whatsapp.net";

    /// A worker with a group we are in, as an admin or not.
    fn group_worker(admin: bool) -> (Worker, std::sync::mpsc::Receiver<Event>) {
        let (mut worker, events, _commands, _wa) = super::super::receipt_tests::worker();
        worker.me_pn = Some(ME.into());
        worker.archive.ensure_chat(GROUP, "Club").unwrap();
        worker
            .archive
            .set_group_info(GROUP, Some("Club"), &[ME.into(), ADA.into()], false)
            .unwrap();
        worker.archive.set_group_rights(GROUP, true, admin).unwrap();
        worker
            .archive
            .set_group_settings(
                GROUP,
                &GroupSettings {
                    admins: vec![ME.into()],
                    ..GroupSettings::default()
                },
            )
            .unwrap();
        (worker, events)
    }

    fn row(worker: &Worker) -> Chat {
        worker.archive.chat(GROUP).unwrap().unwrap()
    }

    fn answer(id: &str, error: Option<&str>) -> MemberAnswer {
        MemberAnswer {
            id: id.into(),
            error: error.map(str::to_owned),
        }
    }

    #[test]
    fn metadata_reads_as_permissions_and_admins() {
        let lids = HashMap::from([("900".to_owned(), "15550000003".to_owned())]);
        let mut metadata = GroupMetadata::new(GROUP.parse().unwrap());
        metadata.is_announcement = true;
        metadata.membership_approval = true;
        metadata.member_add_mode = Some(MemberAddMode::AllMemberAdd);
        metadata.member_link_mode = Some(MemberLinkMode::AdminLink);
        let mut creator = GroupParticipant::new("900@lid".parse().unwrap());
        creator.participant_type = ParticipantType::SuperAdmin;
        let mut creator_details = whatsapp_rust::GroupParticipantDetails::default();
        creator_details.participant_label = Some("  Organizer  ".into());
        creator_details.participant_label_mtime = Some(1_700_000_010);
        creator.details = Some(Box::new(creator_details));
        let mut admin = GroupParticipant::new("200@lid".parse().unwrap());
        admin.phone_number = Some(ADA.parse().unwrap());
        admin.participant_type = ParticipantType::Admin;
        // Joined yesterday, joined long ago, and sent the messages already.
        let joined = crate::util::now() - 86_400;
        let since = |id: &str, joined: i64, sent: bool| {
            let mut details = whatsapp_rust::GroupParticipantDetails::default();
            details.join_time = Some(joined as u64);
            details.group_history_sent = Some(sent);
            let mut member = GroupParticipant::new(id.parse().unwrap());
            member.details = Some(Box::new(details));
            member
        };
        let mut member = since(GRACE, joined, false);
        let member_details = member.details.as_deref_mut().unwrap();
        member_details.participant_label = Some("Coach".into());
        member_details.participant_label_mtime = Some(1_700_000_020);
        let old = since("15550000004@s.whatsapp.net", 1_600_000_000, false);
        let mut told = since("15550000005@s.whatsapp.net", joined, true);
        told.details.as_deref_mut().unwrap().participant_label_mtime = Some(1_700_000_030);
        metadata.member_share_history_mode = Some(MemberShareHistoryMode::AllMemberShare);
        metadata.participant_label_enabled = true;
        metadata.participants = vec![creator, admin, member, old, told];
        let settings = settings_of(&metadata, &lids);
        let mut expected_tags = std::collections::BTreeMap::new();
        expected_tags.insert("15550000003@s.whatsapp.net".into(), "Organizer".into());
        expected_tags.insert(GRACE.into(), "Coach".into());
        assert_eq!(
            settings,
            GroupSettings {
                announce: true,
                members_add: true,
                approval: true,
                members_share_link: false,
                admins: vec!["15550000003@s.whatsapp.net".into(), ADA.into()],
                super_admins: vec!["15550000003@s.whatsapp.net".into()],
                members_share_history: true,
                newcomers: vec![(GRACE.into(), joined)],
                member_tags_enabled: true,
                member_tags: expected_tags,
            }
        );
        assert_eq!(
            member_tag_updates_of(&metadata, &lids),
            vec![
                crate::archive::MemberTagUpdate {
                    member: "15550000003@s.whatsapp.net".into(),
                    tag: Some("Organizer".into()),
                    updated_at: 1_700_000_010,
                },
                crate::archive::MemberTagUpdate {
                    member: GRACE.into(),
                    tag: Some("Coach".into()),
                    updated_at: 1_700_000_020,
                },
                crate::archive::MemberTagUpdate {
                    member: "15550000005@s.whatsapp.net".into(),
                    tag: None,
                    updated_at: 1_700_000_030,
                },
            ]
        );
        // Unsaid modes are WhatsApp's default: admins only.
        let bare = settings_of(&GroupMetadata::new(GROUP.parse().unwrap()), &lids);
        assert!(!bare.members_add && !bare.members_share_link && !bare.member_tags_enabled);
    }

    #[test]
    fn modes_and_errors_translate_to_the_library_and_back() {
        use whatsapp_rust::IqError;
        assert_eq!(add_mode(true), MemberAddMode::AllMemberAdd);
        assert_eq!(add_mode(false), MemberAddMode::AdminAdd);
        assert_eq!(approval_mode(true), MembershipApprovalMode::On);
        assert_eq!(approval_mode(false), MembershipApprovalMode::Off);
        assert_eq!(
            failure_of(&GroupError::Iq(IqError::Timeout)),
            Failure::Timeout
        );
        assert_eq!(
            failure_of(&GroupError::Iq(IqError::NotConnected)),
            Failure::Offline
        );
        assert_eq!(
            failure_of(&GroupError::InvalidRequest("x".into())),
            Failure::Failed
        );
        assert_eq!(
            failure_of(&GroupError::Internal(Box::new(
                whatsapp_rust::SendError::NotLoggedIn
            ))),
            Failure::Offline
        );
        assert_eq!(
            failure_of(&GroupError::Internal(Box::new(
                whatsapp_rust::SendError::Iq(IqError::Timeout)
            ))),
            Failure::Timeout
        );
        assert_eq!(
            failure_of(&GroupError::Internal(Box::new(
                whatsapp_rust::SendError::Client(whatsapp_rust::ClientError::NotConnected)
            ))),
            Failure::Offline
        );
        let lids = HashMap::from([("200".to_owned(), "15550000001".to_owned())]);
        let lid: Jid = "200@lid".parse().unwrap();
        assert_eq!(
            member_answer(&lid, None, Some("403".into()), &lids),
            answer(ADA, Some("403")),
            "a privacy id is filed under its number"
        );
        let grace: Jid = GRACE.parse().unwrap();
        assert_eq!(
            member_answer(&lid, Some(&grace), None, &HashMap::new()),
            answer(GRACE, None)
        );
    }

    /// Nothing reaches WhatsApp unless the group lets us, and without the
    /// link the window hears so at once.
    #[tokio::test]
    async fn requests_are_gated_by_our_rights_and_the_link() {
        let (mut worker, events) = group_worker(false);
        worker
            .handle_command(Command::GroupInviteLink {
                chat: GROUP.into(),
                reset: false,
            })
            .await;
        worker
            .handle_command(Command::AddGroupMembers {
                chat: GROUP.into(),
                members: vec![GRACE.into()],
                share_history: false,
            })
            .await;
        worker
            .handle_command(Command::SetGroupPermission {
                chat: GROUP.into(),
                permission: Permission::SendMessages,
                members: false,
            })
            .await;
        worker
            .handle_command(Command::ChangeGroupMember {
                chat: GROUP.into(),
                member: ADA.into(),
                change: MemberChange::Remove,
            })
            .await;
        let refused: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::GroupInviteLink { result, .. } => Some(result.err()),
                Event::GroupMembersAdded { result, .. } => Some(result.err()),
                Event::GroupPermissionSaved { result, .. } => Some(result.err()),
                Event::GroupMemberChanged { result, .. } => Some(result.err()),
                _ => None,
            })
            .collect();
        assert_eq!(refused, [Some(Failure::Refused); 4], "a member may do none");
        assert!(
            worker.group_info_queue.contains(&GROUP.to_owned()),
            "a refusal relearns our rights"
        );

        // An admin is allowed, but there is no link to WhatsApp here.
        let (mut worker, events) = group_worker(true);
        worker
            .handle_command(Command::GroupInviteLink {
                chat: GROUP.into(),
                reset: true,
            })
            .await;
        worker
            .handle_command(Command::ChangeGroupMember {
                chat: GROUP.into(),
                member: ME.into(),
                change: MemberChange::Demote,
            })
            .await;
        let answers: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::GroupInviteLink { result, .. } => Some(result.err()),
                Event::GroupMemberChanged { result, .. } => Some(result.err()),
                _ => None,
            })
            .collect();
        assert_eq!(
            answers,
            [Some(Failure::Offline), Some(Failure::Refused)],
            "offline, and never a change to ourselves"
        );
    }

    #[tokio::test]
    async fn added_people_are_filed_and_the_refused_named_by_reason() {
        let (mut worker, events) = group_worker(true);
        let tom = "15550000003@s.whatsapp.net";
        worker
            .handle_command(Command::GroupManaged {
                chat: GROUP.into(),
                answer: GroupAnswer::Added {
                    result: Ok(vec![
                        answer(GRACE, None),
                        answer(tom, Some("403")),
                        answer(ADA, Some("409")),
                    ]),
                    history: Some(HistoryShare::Shared(3)),
                },
            })
            .await;
        assert_eq!(row(&worker).participants, [ME, ADA, GRACE]);
        let added = events.try_iter().find_map(|event| match event {
            Event::GroupMembersAdded { result, .. } => Some(result),
            _ => None,
        });
        assert_eq!(
            added,
            Some(Ok(Added {
                chat: GROUP.into(),
                added: vec![GRACE.into(), ADA.into()],
                refused: vec![(tom.into(), Refusal::Privacy)],
                history: Some(HistoryShare::Shared(3)),
            }))
        );
    }

    /// Only plain text that reached the server is offered as group history,
    /// stripped to its text, and a link preview's text counts as plain text.
    #[test]
    fn group_history_offers_only_sent_text() {
        use crate::archive::RawHistoryRow;
        use wa::web_message_info::Status;
        let group = "120363000000000000@g.us";
        let text = |text: &str| {
            let mut message = wa::Message::default();
            message.conversation = Some(text.into());
            message.encode_to_vec()
        };
        let row = |id: &str, from_me: bool, status: Delivery, raw: Vec<u8>| RawHistoryRow {
            id: id.into(),
            sender: GRACE.into(),
            from_me,
            timestamp: 1_700_000_000,
            status,
            raw,
        };
        let record = history_record(group, row("in", false, Delivery::None, text("hi"))).unwrap();
        assert_eq!(record.status, Some(Status::DELIVERY_ACK));
        assert_eq!(record.participant.as_deref(), Some(GRACE));
        let key = record.key.as_option().unwrap();
        assert_eq!(key.remote_jid.as_deref(), Some(group));
        assert_eq!(key.id.as_deref(), Some("in"));
        assert_eq!(
            record.message.as_option().unwrap().conversation.as_deref(),
            Some("hi")
        );
        let read = history_record(group, row("read", true, Delivery::Read, text("yo"))).unwrap();
        assert_eq!(read.status, Some(Status::READ));
        for unsent in [Delivery::Pending, Delivery::Failed] {
            assert!(history_record(group, row("x", true, unsent, text("no"))).is_none());
        }
        let mut linked = wa::Message::default();
        linked.extended_text_message = MessageField::some({
            let mut extended = wa::message::ExtendedTextMessage::default();
            extended.text = Some("see https://example.com".into());
            extended.matched_text = Some("https://example.com".into());
            extended
        });
        let shared = history_record(
            group,
            row("link", false, Delivery::None, linked.encode_to_vec()),
        )
        .unwrap();
        let content = shared.message.as_option().unwrap();
        assert_eq!(
            content.conversation.as_deref(),
            Some("see https://example.com")
        );
        assert!(!content.extended_text_message.is_set());
        let mut photo = wa::Message::default();
        photo.image_message = MessageField::some(Default::default());
        assert!(
            history_record(
                group,
                row("pic", false, Delivery::None, photo.encode_to_vec())
            )
            .is_none()
        );
    }

    /// An accepted permission is filed, and metadata asked for before it
    /// cannot bring the old one back.
    #[tokio::test]
    async fn an_accepted_permission_outlives_older_metadata() {
        let (mut worker, _events) = group_worker(true);
        let before = worker.settings_generation.get(GROUP).copied().unwrap_or(0);
        for (permission, members) in [
            (Permission::EditInfo, true),
            (Permission::SendMessages, false),
            (Permission::AddMembers, true),
            (Permission::ApproveMembers, true),
        ] {
            worker
                .handle_command(Command::GroupManaged {
                    chat: GROUP.into(),
                    answer: GroupAnswer::Permission {
                        permission,
                        members,
                        result: Ok(()),
                    },
                })
                .await;
        }
        let filed = row(&worker);
        assert_eq!(filed.info_locked, Some(false));
        let settings = filed.group_settings.unwrap();
        assert!(settings.announce && settings.members_add && settings.approval);

        worker.request_group_info(GROUP, true);
        let generation = worker
            .group_info_generation
            .get(GROUP)
            .copied()
            .unwrap_or(0);
        worker
            .handle_command(Command::GroupInfo {
                chat: GROUP.into(),
                request_generation: generation,
                name: Some("Club".into()),
                description: String::new(),
                description_generation: 0,
                participants: vec![ME.into()],
                read_only: false,
                ephemeral_expiration: None,
                ephemeral_setting_timestamp: None,
                leave_generation: 0,
                info_locked: true,
                admin: true,
                subject_generation: 0,
                settings: GroupSettings::default(),
                settings_generation: before,
                member_tag_updates: Vec::new(),
            })
            .await;
        let filed = row(&worker);
        assert_eq!(
            filed.info_locked,
            Some(false),
            "the older snapshot is ignored"
        );
        assert!(filed.group_settings.unwrap().announce);
        assert_eq!(filed.participants, [ME, ADA], "and so are its members");
    }

    #[tokio::test]
    async fn accepted_member_changes_move_admins_and_members() {
        let (mut worker, events) = group_worker(true);
        for change in [
            MemberChange::Promote,
            MemberChange::Demote,
            MemberChange::Promote,
        ] {
            worker
                .handle_command(Command::GroupManaged {
                    chat: GROUP.into(),
                    answer: GroupAnswer::Member {
                        member: ADA.into(),
                        change,
                        result: Ok(vec![answer(ADA, None)]),
                    },
                })
                .await;
        }
        assert!(row(&worker).is_group_admin(ADA));
        worker
            .handle_command(Command::GroupManaged {
                chat: GROUP.into(),
                answer: GroupAnswer::Member {
                    member: ADA.into(),
                    change: MemberChange::Remove,
                    result: Ok(vec![answer(ADA, None)]),
                },
            })
            .await;
        let filed = row(&worker);
        assert_eq!(filed.participants, [ME]);
        assert!(!filed.is_group_admin(ADA));
        events.try_iter().for_each(drop);

        // A per-person refusal is a failure, and nothing is filed.
        worker
            .handle_command(Command::GroupManaged {
                chat: GROUP.into(),
                answer: GroupAnswer::Member {
                    member: ME.into(),
                    change: MemberChange::Demote,
                    result: Ok(vec![answer(ME, Some("403"))]),
                },
            })
            .await;
        assert!(row(&worker).is_group_admin(ME));
        let changed = events.try_iter().find_map(|event| match event {
            Event::GroupMemberChanged { result, .. } => Some(result),
            _ => None,
        });
        assert_eq!(changed, Some(Err(Failure::Refused)));
    }

    #[tokio::test]
    async fn the_invite_link_reaches_the_window_unlogged() {
        let (mut worker, events) = group_worker(true);
        let link = InviteLink::new("https://chat.whatsapp.com/Demo123".into()).unwrap();
        worker
            .handle_command(Command::GroupManaged {
                chat: GROUP.into(),
                answer: GroupAnswer::Link {
                    reset: true,
                    result: Ok(link.clone()),
                },
            })
            .await;
        let event = events
            .try_iter()
            .find(|event| matches!(event, Event::GroupInviteLink { .. }))
            .expect("the link is sent on");
        assert!(!format!("{event:?}").contains("Demo123"));
        assert!(matches!(
            event,
            Event::GroupInviteLink { reset: true, result: Ok(got), .. } if got == link
        ));
    }

    #[tokio::test]
    async fn member_tag_requests_gate_validate_and_persist_against_stale_metadata() {
        let (mut worker, events) = group_worker(false);

        // Disabled by default until metadata sets participant_label_enabled.
        worker
            .handle_command(Command::SetMemberTag {
                chat: GROUP.into(),
                tag: Some("Coach".into()),
            })
            .await;
        assert!(events.try_iter().any(|event| matches!(
            event,
            Event::MemberTagSaved {
                chat,
                tag: Some(tag),
                result: Err(Failure::Refused),
            } if chat == GROUP && tag == "Coach"
        )));
        assert!(
            worker.group_info_queue.contains(&GROUP.to_owned()),
            "refusal in a group refreshes metadata"
        );
        worker.group_info_queue.clear();
        worker.group_info_requested.clear();

        // Direct chats are refused without queueing a group metadata fetch.
        worker
            .handle_command(Command::SetMemberTag {
                chat: ADA.into(),
                tag: Some("Coach".into()),
            })
            .await;
        assert!(events.try_iter().any(|event| matches!(
            event,
            Event::MemberTagSaved {
                chat,
                result: Err(Failure::Refused),
                ..
            } if chat == ADA
        )));
        assert!(worker.group_info_queue.is_empty());

        // Enable member tags for this group.
        worker
            .archive
            .set_group_metadata_settings(
                GROUP,
                &GroupSettings {
                    member_tags_enabled: true,
                    ..GroupSettings::default()
                },
                &[],
                true,
            )
            .unwrap();

        // Invalid tag text fails locally without touching WhatsApp or metadata.
        for bad in [
            "x".repeat(crate::model::MEMBER_TAG_LIMIT + 1),
            "https://example.com".into(),
            "Verified ✓".into(),
            "Line 1\nLine 2".into(),
        ] {
            worker
                .handle_command(Command::SetMemberTag {
                    chat: GROUP.into(),
                    tag: Some(bad),
                })
                .await;
            assert!(events.try_iter().any(|event| matches!(
                event,
                Event::MemberTagSaved {
                    chat,
                    result: Err(Failure::Failed),
                    ..
                } if chat == GROUP
            )));
        }

        // Clearing when already unset (including whitespace-only input) is a no-op Ok(()).
        worker
            .handle_command(Command::SetMemberTag {
                chat: GROUP.into(),
                tag: Some("   ".into()),
            })
            .await;
        assert!(events.try_iter().any(|event| matches!(
            event,
            Event::MemberTagSaved {
                chat,
                tag: None,
                result: Ok(()),
            } if chat == GROUP
        )));

        // Setting a new tag while disconnected reports Offline.
        worker
            .handle_command(Command::SetMemberTag {
                chat: GROUP.into(),
                tag: Some("  Coach  ".into()),
            })
            .await;
        assert!(events.try_iter().any(|event| matches!(
            event,
            Event::MemberTagSaved {
                chat,
                tag: Some(tag),
                result: Err(Failure::Offline),
            } if chat == GROUP && tag == "Coach"
        )));

        // Accepted set files our tag, emits ChatUpdated before MemberTagSaved,
        // and does not toggle GroupSaving.
        worker
            .handle_command(Command::GroupManaged {
                chat: GROUP.into(),
                answer: GroupAnswer::MemberTag {
                    tag: Some("Coach".into()),
                    updated_at: 200,
                    result: Ok(()),
                },
            })
            .await;
        assert_eq!(row(&worker).member_tag(ME), Some("Coach"));
        let emitted: Vec<_> = events.try_iter().collect();
        assert!(
            !emitted
                .iter()
                .any(|e| matches!(e, Event::GroupSaving { .. }))
        );
        let updated_at_idx = emitted.iter().position(|e| {
            matches!(
                e,
                Event::ChatUpdated(c) if c.id == GROUP && c.member_tag(ME) == Some("Coach")
            )
        });
        let saved_at_idx = emitted.iter().position(|e| {
            matches!(
                e,
                Event::MemberTagSaved {
                    chat,
                    tag: Some(tag),
                    result: Ok(()),
                } if chat == GROUP && tag == "Coach"
            )
        });
        assert!(updated_at_idx.is_some() && updated_at_idx < saved_at_idx);

        // Stale metadata with an older label cannot overwrite our accepted tag.
        worker
            .handle_command(Command::GroupInfo {
                chat: GROUP.into(),
                request_generation: worker
                    .group_info_generation
                    .get(GROUP)
                    .copied()
                    .unwrap_or(0),
                name: Some("Club".into()),
                description: String::new(),
                description_generation: 0,
                participants: vec![ME.into(), ADA.into()],
                read_only: false,
                ephemeral_expiration: None,
                ephemeral_setting_timestamp: None,
                leave_generation: 0,
                info_locked: true,
                admin: false,
                subject_generation: 0,
                settings: GroupSettings {
                    member_tags_enabled: true,
                    ..GroupSettings::default()
                },
                settings_generation: worker.settings_generation.get(GROUP).copied().unwrap_or(0),
                member_tag_updates: vec![crate::archive::MemberTagUpdate {
                    member: ME.into(),
                    tag: Some("Old".into()),
                    updated_at: 150,
                }],
            })
            .await;
        assert_eq!(row(&worker).member_tag(ME), Some("Coach"));

        // Accepted clear removes the tag and survives stale metadata carrying "Coach".
        worker
            .handle_command(Command::GroupManaged {
                chat: GROUP.into(),
                answer: GroupAnswer::MemberTag {
                    tag: None,
                    updated_at: 250,
                    result: Ok(()),
                },
            })
            .await;
        assert_eq!(row(&worker).member_tag(ME), None);
        worker
            .handle_command(Command::GroupInfo {
                chat: GROUP.into(),
                request_generation: worker
                    .group_info_generation
                    .get(GROUP)
                    .copied()
                    .unwrap_or(0),
                name: Some("Club".into()),
                description: String::new(),
                description_generation: 0,
                participants: vec![ME.into(), ADA.into()],
                read_only: false,
                ephemeral_expiration: None,
                ephemeral_setting_timestamp: None,
                leave_generation: 0,
                info_locked: true,
                admin: false,
                subject_generation: 0,
                settings: GroupSettings {
                    member_tags_enabled: true,
                    ..GroupSettings::default()
                },
                settings_generation: worker.settings_generation.get(GROUP).copied().unwrap_or(0),
                member_tag_updates: vec![crate::archive::MemberTagUpdate {
                    member: ME.into(),
                    tag: Some("Coach".into()),
                    updated_at: 200,
                }],
            })
            .await;
        assert_eq!(row(&worker).member_tag(ME), None);

        // If persisting an accepted mutation locally fails, surface the error
        // and queue a metadata refresh instead of reporting Ok(()) with stale state.
        worker.group_info_queue.clear();
        worker.group_info_requested.clear();
        worker.archive.fail_member_tag_writes().unwrap();
        events.try_iter().for_each(drop);
        worker
            .handle_command(Command::GroupManaged {
                chat: GROUP.into(),
                answer: GroupAnswer::MemberTag {
                    tag: Some("Captain".into()),
                    updated_at: 300,
                    result: Ok(()),
                },
            })
            .await;
        assert!(events.try_iter().any(|event| matches!(
            event,
            Event::MemberTagSaved {
                chat,
                tag: Some(tag),
                result: Err(Failure::Failed),
            } if chat == GROUP && tag == "Captain"
        )));
        assert!(
            worker.group_info_queue.contains(&GROUP.to_owned()),
            "local archive failure queues metadata refresh to repair"
        );
    }
}
