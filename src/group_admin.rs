//! Running a group from its info panel: the invite link, adding people,
//! the group's permissions, and what its members may be made.
//!
//! The panel draws from the chat's `GroupSettings` and pushes `Action`s;
//! `App` sends the matching `Command`s, and the worker files each change in
//! the archive only once WhatsApp accepts it.

use std::fmt;

use crate::i18n::{Locale, gettext};
use crate::model::{Chat, ChatId};

/// One of WhatsApp's "Group permissions".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    /// Edit group settings: the name, photo, description and timer.
    EditInfo,
    /// Send new messages.
    SendMessages,
    /// Add other members.
    AddMembers,
    /// Approve new members before they join.
    ApproveMembers,
}

impl Permission {
    /// The switches in the order WhatsApp lists them.
    pub const ALL: [Self; 4] = [
        Self::EditInfo,
        Self::SendMessages,
        Self::AddMembers,
        Self::ApproveMembers,
    ];

    /// A short name for the log.
    pub fn kind(self) -> &'static str {
        match self {
            Self::EditInfo => "edit info",
            Self::SendMessages => "send messages",
            Self::AddMembers => "add members",
            Self::ApproveMembers => "approve members",
        }
    }

    /// Whether the switch is on for `chat`: members may (or, for approval,
    /// admins approve). `None` until the metadata has said.
    pub fn value(self, chat: &Chat) -> Option<bool> {
        let settings = chat.group_settings.as_ref();
        match self {
            Self::EditInfo => chat.info_locked.map(|locked| !locked),
            Self::SendMessages => settings.map(|settings| !settings.announce),
            Self::AddMembers => settings.map(|settings| settings.members_add),
            Self::ApproveMembers => settings.map(|settings| settings.approval),
        }
    }

    /// The switch's label. Literal calls, so xgettext extracts each.
    pub fn label(self, locale: Locale) -> String {
        match self {
            Self::EditInfo => gettext(locale, "Edit group settings"),
            Self::SendMessages => gettext(locale, "Send new messages"),
            Self::AddMembers => gettext(locale, "Add other members"),
            Self::ApproveMembers => gettext(locale, "Approve new members"),
        }
        .into_owned()
    }

    /// The line under the label.
    pub fn description(self, locale: Locale) -> String {
        match self {
            Self::EditInfo => gettext(
                locale,
                "Change the group's name, photo, description and disappearing messages.",
            ),
            Self::SendMessages => gettext(locale, "Write in the group."),
            Self::AddMembers => gettext(locale, "Add people to the group."),
            Self::ApproveMembers => gettext(
                locale,
                "When turned on, admins must approve anyone who wants to join.",
            ),
        }
        .into_owned()
    }
}

/// What a member may be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemberChange {
    Promote,
    Demote,
    /// Send them the group's recent messages, while WhatsApp still allows it.
    ShareHistory,
    Remove,
}

impl MemberChange {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Promote => "promote",
            Self::Demote => "demote",
            Self::ShareHistory => "share history",
            Self::Remove => "remove",
        }
    }
}

/// The changes the member menu offers for `member`: none for ourselves, for
/// the creator, or unless we run the group. `ours` holds every id we may be
/// listed under.
pub fn member_changes(chat: &Chat, member: &str, ours: &[&str]) -> Vec<MemberChange> {
    Roles::of(chat).changes(member, ours)
}

/// What the member list needs of a group to offer its menu, taken once per
/// frame rather than borrowed from the chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roles {
    pub manage: bool,
    pub admins: Vec<String>,
    pub creators: Vec<String>,
    /// Whether we may share the group's recent messages, and with whom.
    pub shares_history: bool,
    pub newcomers: Vec<String>,
}

/// How long after joining WhatsApp still lets someone be sent the recent
/// messages: its own default. WhatsApp checks it again when asked.
pub const NEWCOMER_SECS: i64 = 30 * 24 * 60 * 60;

impl Roles {
    pub fn of(chat: &Chat) -> Self {
        let settings = chat.group_settings.as_ref();
        Self {
            manage: chat.can_manage_group(),
            admins: settings.map(|s| s.admins.clone()).unwrap_or_default(),
            creators: settings.map(|s| s.super_admins.clone()).unwrap_or_default(),
            // A disappearing message must not outlive its timer in someone
            // else's copy, so such groups share nothing.
            shares_history: chat.can_share_history() && chat.disappearing_timer().is_none(),
            newcomers: settings
                .map(|s| {
                    let since = crate::util::now() - NEWCOMER_SECS;
                    s.newcomers
                        .iter()
                        .filter(|(_, joined)| *joined >= since)
                        .map(|(id, _)| id.clone())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    pub fn is_admin(&self, member: &str) -> bool {
        self.admins.iter().any(|id| id == member)
    }

    pub fn changes(&self, member: &str, ours: &[&str]) -> Vec<MemberChange> {
        if ours.contains(&member) {
            return Vec::new();
        }
        let mut changes = Vec::new();
        if self.shares_history && self.newcomers.iter().any(|id| id == member) {
            changes.push(MemberChange::ShareHistory);
        }
        if self.manage && !self.creators.iter().any(|id| id == member) {
            changes.push(if self.is_admin(member) {
                MemberChange::Demote
            } else {
                MemberChange::Promote
            });
            changes.push(MemberChange::Remove);
        }
        changes
    }
}

/// A group's invite link, `https://chat.whatsapp.com/<code>`. Anyone holding
/// it can join, so it is never written to the log: its `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct InviteLink(String);

impl InviteLink {
    /// The link WhatsApp answered with. Only its own links are taken.
    pub fn new(link: String) -> Option<Self> {
        let code = link.strip_prefix("https://chat.whatsapp.com/")?;
        (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric())).then_some(Self(link))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for InviteLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("InviteLink(..)")
    }
}

/// The info panel's link row: asked for, known, or refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    Loading,
    Known(InviteLink),
    Failed(Failure),
}

/// Why a change to a group did not happen, in the window's terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// There is no link to WhatsApp.
    Offline,
    /// WhatsApp did not answer in time.
    Timeout,
    /// We may not make it (no longer an admin, a locked setting).
    Refused,
    RateLimited,
    /// Anything else.
    Failed,
}

impl Failure {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Timeout => "timeout",
            Self::Refused => "refused",
            Self::RateLimited => "rate limited",
            Self::Failed => "failed",
        }
    }

    /// The failure an IQ error code stands for.
    pub fn from_code(code: u16) -> Self {
        match code {
            401 | 403 => Self::Refused,
            429 => Self::RateLimited,
            408 | 504 => Self::Timeout,
            _ => Self::Failed,
        }
    }

    /// What the toast says about a change that did not happen.
    pub fn message(self, locale: Locale) -> String {
        match self {
            Self::Offline => gettext(locale, "Connect to WhatsApp to change the group."),
            Self::Timeout => gettext(locale, "WhatsApp did not answer in time. Try again."),
            Self::Refused => gettext(locale, "Only group admins can do that."),
            Self::RateLimited => gettext(locale, "Too many changes at once. Try again later."),
            Self::Failed => gettext(locale, "Could not change the group. Try again."),
        }
        .into_owned()
    }

    /// What the link row says when the link could not be had.
    pub fn link_message(self, locale: Locale) -> String {
        match self {
            Self::Offline => gettext(locale, "Connect to WhatsApp to see the invite link."),
            Self::Refused => gettext(locale, "Only group admins can see the invite link."),
            _ => gettext(locale, "Could not get the invite link."),
        }
        .into_owned()
    }

    /// What the dialog or toast says when a member tag change did not happen.
    pub fn member_tag_message(self, locale: Locale) -> String {
        match self {
            Self::Offline => gettext(locale, "Connect to WhatsApp to change your member tag."),
            Self::Timeout => gettext(locale, "WhatsApp did not answer in time. Try again."),
            Self::Refused => gettext(locale, "Member tags are not available in this group."),
            Self::RateLimited => gettext(locale, "Too many changes at once. Try again later."),
            Self::Failed => gettext(locale, "Could not update your member tag. Try again."),
        }
        .into_owned()
    }
}

/// Why a member tag draft cannot be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberTagError {
    TooLong,
    HasLink,
    HasCheckmark,
    HasControlChars,
}

impl MemberTagError {
    /// Localized validation message shown under the Member Tag input field.
    pub fn message(self, locale: Locale) -> String {
        match self {
            Self::TooLong => gettext(locale, "Member tags can be at most {count} characters.")
                .replace("{count}", &crate::model::MEMBER_TAG_LIMIT.to_string()),
            Self::HasLink => gettext(locale, "Member tags cannot contain links.").into_owned(),
            Self::HasCheckmark => {
                gettext(locale, "Member tags cannot contain checkmarks.").into_owned()
            }
            Self::HasControlChars => gettext(
                locale,
                "Member tags must be a single line without control characters.",
            )
            .into_owned(),
        }
    }
}

/// Validates and trims a member tag draft against WhatsApp's documented rules:
/// at most 30 characters, single line without control characters, and no links
/// or checkmarks. Any additional character restrictions are left to WhatsApp.
/// Returns `Ok(None)` for empty or whitespace-only input.
pub fn validate_member_tag(raw: &str) -> Result<Option<String>, MemberTagError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > crate::model::MEMBER_TAG_LIMIT {
        return Err(MemberTagError::TooLong);
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(MemberTagError::HasControlChars);
    }
    let lower = trimmed.to_ascii_lowercase();
    if !crate::markup::links(trimmed).is_empty()
        || lower.contains("://")
        || lower.starts_with("www.")
        || lower.contains(" www.")
    {
        return Err(MemberTagError::HasLink);
    }
    if trimmed.chars().any(is_checkmark) {
        return Err(MemberTagError::HasCheckmark);
    }
    Ok(Some(trimmed.to_owned()))
}

/// Flattens line breaks and control characters in a received member tag so it
/// always paints cleanly on a single line.
pub fn sanitize_member_tag_display(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len());
    let mut prev_space = false;
    for c in tag.trim().chars() {
        if matches!(c, '\r' | '\n' | '\t' | '\u{2028}' | '\u{2029}') {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else if !c.is_control() {
            out.push(c);
            prev_space = c == ' ';
        }
    }
    out.trim().to_owned()
}

fn is_checkmark(c: char) -> bool {
    matches!(
        c,
        '\u{2713}'
            | '\u{2714}'
            | '\u{2611}'
            | '\u{2705}'
            | '\u{1F5F8}'
            | '\u{1F5F9}'
            | '\u{2717}'
            | '\u{2718}'
            | '\u{2612}'
    )
}

/// Why WhatsApp would not add one person, from its per-person error code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Their privacy settings let only some people add them (403).
    Privacy,
    /// They left the group recently and cannot be added back yet (408).
    RecentlyLeft,
    /// The group has no more room (500).
    Full,
    /// Anything else, such as a number not on WhatsApp.
    Other,
}

impl Refusal {
    pub fn from_code(code: &str) -> Self {
        match code {
            "403" => Self::Privacy,
            "408" => Self::RecentlyLeft,
            "500" => Self::Full,
            _ => Self::Other,
        }
    }
}

/// What WhatsApp did with an Add members request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub chat: ChatId,
    /// The people now in the group, by canonical chat id.
    pub added: Vec<ChatId>,
    /// The people WhatsApp would not add, with why.
    pub refused: Vec<(ChatId, Refusal)>,
    /// What became of sharing the group's recent messages with them, when
    /// that was asked for.
    pub history: Option<HistoryShare>,
}

/// What became of sharing a group's recent messages with people just added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryShare {
    /// This many messages went to the new members.
    Shared(usize),
    /// The group has disappearing messages on, so nothing was shared.
    Disappearing,
    /// WhatsApp has not turned history sharing on for this group or account.
    TurnedOff,
    /// WhatsApp would not let us share this group's history.
    NotAllowed,
    /// A community or other group that cannot take shared history.
    Unsupported,
    /// No recent text message could be shared.
    NothingToShare,
    /// They joined too long ago, or were sent the messages already.
    TooLate,
    /// Sharing was tried and did not go through.
    Failed,
}

impl HistoryShare {
    /// Whether the toast reports a failure rather than news.
    pub fn failed(self) -> bool {
        matches!(self, Self::Failed)
    }

    /// The toast. Literal calls, so xgettext extracts each.
    pub fn message(self, locale: Locale) -> String {
        match self {
            Self::Shared(count) => crate::i18n::ngettext(
                locale,
                "Shared {count} recent message with the new members",
                "Shared {count} recent messages with the new members",
                u32::try_from(count).unwrap_or(u32::MAX),
            )
            .replace("{count}", &count.to_string()),
            Self::Disappearing => gettext(
                locale,
                "Recent messages are not shared while disappearing messages are on.",
            )
            .into_owned(),
            Self::TurnedOff => gettext(
                locale,
                "WhatsApp has not turned on sharing recent messages for this group yet.",
            )
            .into_owned(),
            Self::NotAllowed => gettext(
                locale,
                "WhatsApp did not let you share this group's recent messages.",
            )
            .into_owned(),
            Self::Unsupported => gettext(
                locale,
                "This group cannot share its recent messages with new members.",
            )
            .into_owned(),
            Self::NothingToShare => gettext(
                locale,
                "There were no recent text messages to share with the new members.",
            )
            .into_owned(),
            Self::TooLate => gettext(
                locale,
                "WhatsApp shares recent messages once, and only with people who joined lately.",
            )
            .into_owned(),
            Self::Failed => gettext(
                locale,
                "Could not share the recent messages. Try again from the member's menu in the group's info.",
            )
            .into_owned(),
        }
    }
}

/// The toasts that tell who could not be added, one per reason, given each
/// person's name.
pub fn refused_messages(locale: Locale, refused: &[(String, Refusal)]) -> Vec<String> {
    let mut said = Vec::new();
    for reason in [
        Refusal::Privacy,
        Refusal::RecentlyLeft,
        Refusal::Full,
        Refusal::Other,
    ] {
        let names: Vec<&str> = refused
            .iter()
            .filter(|(_, why)| *why == reason)
            .map(|(name, _)| name.as_str())
            .collect();
        if names.is_empty() {
            continue;
        }
        let template = match reason {
            Refusal::Privacy => gettext(
                locale,
                "{names} could not be added to the group. Their privacy settings may not allow it. You can send them the invite link.",
            ),
            Refusal::RecentlyLeft => gettext(
                locale,
                "{names} left the group recently and cannot be added back yet.",
            ),
            Refusal::Full => gettext(locale, "The group is full. {names} could not be added."),
            Refusal::Other => gettext(locale, "{names} could not be added to the group."),
        };
        said.push(template.replace("{names}", &names.join(", ")));
    }
    said
}

/// What the toast says once a member change is accepted.
pub fn changed_message(locale: Locale, change: MemberChange, name: &str) -> String {
    match change {
        MemberChange::Promote => gettext(locale, "{name} is now a group admin."),
        MemberChange::Demote => gettext(locale, "{name} is no longer a group admin."),
        MemberChange::Remove => gettext(locale, "{name} was removed from the group."),
        // Its toast says how many messages went (`HistoryShare::message`).
        MemberChange::ShareHistory => return String::new(),
    }
    .replace("{name}", name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::GroupSettings;

    fn group(admin: bool) -> Chat {
        let mut chat = Chat::new("120363000000000001@g.us".into(), "Club".into());
        chat.admin = admin;
        chat.info_locked = Some(true);
        chat.participants = vec!["1@s.whatsapp.net".into(), "2@s.whatsapp.net".into()];
        chat
    }

    #[test]
    fn nothing_is_offered_before_the_metadata_says() {
        let chat = group(false);
        assert!(!chat.can_add_members());
        assert!(!chat.can_share_invite_link());
        assert!(!chat.can_manage_group());
        assert_eq!(Permission::SendMessages.value(&chat), None);
        assert_eq!(Permission::EditInfo.value(&chat), Some(false));
    }

    #[test]
    fn members_add_and_share_only_when_the_group_lets_them() {
        let mut chat = group(false);
        chat.group_settings = Some(GroupSettings::default());
        assert!(!chat.can_add_members(), "admins only, by default");
        assert!(!chat.can_share_invite_link());
        assert!(!chat.can_manage_group());
        chat.group_settings = Some(GroupSettings {
            members_add: true,
            members_share_link: true,
            ..GroupSettings::default()
        });
        assert!(chat.can_add_members());
        assert!(chat.can_share_invite_link());
        assert!(!chat.can_manage_group(), "permissions stay with admins");
        chat.left = true;
        assert!(!chat.can_add_members(), "a group we left is not ours");
        assert!(!chat.can_share_invite_link());
    }

    #[test]
    fn admins_run_the_group_whatever_it_allows_members() {
        let mut chat = group(true);
        chat.group_settings = Some(GroupSettings::default());
        assert!(chat.can_add_members());
        assert!(chat.can_share_invite_link());
        assert!(chat.can_manage_group());
        let direct = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        assert!(!direct.can_manage_group(), "only groups have admins");
    }

    #[test]
    fn the_member_menu_spares_us_and_the_creator() {
        let mut chat = group(true);
        chat.group_settings = Some(GroupSettings {
            admins: vec!["1@s.whatsapp.net".into(), "me@s.whatsapp.net".into()],
            super_admins: vec!["9@s.whatsapp.net".into()],
            ..GroupSettings::default()
        });
        let ours = ["me@s.whatsapp.net"];
        assert_eq!(
            member_changes(&chat, "1@s.whatsapp.net", &ours),
            [MemberChange::Demote, MemberChange::Remove]
        );
        assert_eq!(
            member_changes(&chat, "2@s.whatsapp.net", &ours),
            [MemberChange::Promote, MemberChange::Remove]
        );
        assert!(member_changes(&chat, "me@s.whatsapp.net", &ours).is_empty());
        assert!(member_changes(&chat, "9@s.whatsapp.net", &ours).is_empty());
        chat.admin = false;
        assert!(member_changes(&chat, "2@s.whatsapp.net", &ours).is_empty());
    }

    #[test]
    fn the_member_menu_shares_history_with_newcomers_only() {
        let mut chat = group(false);
        let now = crate::util::now();
        chat.group_settings = Some(GroupSettings {
            members_share_history: true,
            newcomers: vec![
                ("1@s.whatsapp.net".into(), now - 60),
                ("2@s.whatsapp.net".into(), now - NEWCOMER_SECS - 60),
            ],
            ..GroupSettings::default()
        });
        assert_eq!(
            member_changes(&chat, "1@s.whatsapp.net", &[]),
            [MemberChange::ShareHistory],
            "a member who may share is offered that alone"
        );
        assert!(member_changes(&chat, "2@s.whatsapp.net", &[]).is_empty());
        assert!(member_changes(&chat, "1@s.whatsapp.net", &["1@s.whatsapp.net"]).is_empty());
        chat.ephemeral_expiration = Some(86_400);
        assert!(member_changes(&chat, "1@s.whatsapp.net", &[]).is_empty());
        chat.ephemeral_expiration = None;
        chat.group_settings.as_mut().unwrap().members_share_history = false;
        assert!(member_changes(&chat, "1@s.whatsapp.net", &[]).is_empty());
        chat.admin = true;
        assert_eq!(
            member_changes(&chat, "1@s.whatsapp.net", &[]),
            [
                MemberChange::ShareHistory,
                MemberChange::Promote,
                MemberChange::Remove
            ]
        );
    }

    #[test]
    fn the_permission_switches_read_what_members_may_do() {
        let mut chat = group(true);
        chat.info_locked = Some(false);
        chat.group_settings = Some(GroupSettings {
            announce: true,
            members_add: true,
            approval: true,
            ..GroupSettings::default()
        });
        assert_eq!(Permission::EditInfo.value(&chat), Some(true));
        assert_eq!(Permission::SendMessages.value(&chat), Some(false));
        assert_eq!(Permission::AddMembers.value(&chat), Some(true));
        assert_eq!(Permission::ApproveMembers.value(&chat), Some(true));
    }

    #[test]
    fn an_invite_link_is_whatsapps_own_and_never_shows_in_the_log() {
        let link = InviteLink::new("https://chat.whatsapp.com/AbC123".into()).unwrap();
        assert_eq!(link.as_str(), "https://chat.whatsapp.com/AbC123");
        assert_eq!(format!("{link:?}"), "InviteLink(..)");
        let state = LinkState::Known(link);
        assert!(!format!("{state:?}").contains("AbC123"));
        assert!(InviteLink::new("https://example.com/AbC123".into()).is_none());
        assert!(InviteLink::new("https://chat.whatsapp.com/".into()).is_none());
        assert!(InviteLink::new("https://chat.whatsapp.com/a/../b".into()).is_none());
    }

    #[test]
    fn refusals_are_told_by_name_one_toast_per_reason() {
        let said = refused_messages(
            Locale::English,
            &[
                ("Ada".into(), Refusal::Privacy),
                ("Grace".into(), Refusal::Privacy),
                ("Tom".into(), Refusal::RecentlyLeft),
            ],
        );
        assert_eq!(
            said,
            [
                "Ada, Grace could not be added to the group. Their privacy settings may not allow it. You can send them the invite link.",
                "Tom left the group recently and cannot be added back yet.",
            ]
        );
        assert!(refused_messages(Locale::English, &[]).is_empty());
        assert_eq!(Refusal::from_code("403"), Refusal::Privacy);
        assert_eq!(Refusal::from_code("409"), Refusal::Other);
        assert_eq!(Failure::from_code(403), Failure::Refused);
        assert_eq!(Failure::from_code(429), Failure::RateLimited);
        assert_eq!(Failure::from_code(500), Failure::Failed);
    }

    #[test]
    fn member_tag_validation_allows_unicode_and_rejects_disallowed_inputs() {
        assert_eq!(validate_member_tag("   "), Ok(None));
        assert_eq!(
            validate_member_tag("  Anna's Dad  "),
            Ok(Some("Anna's Dad".into()))
        );
        assert_eq!(
            validate_member_tag("Co-captain (U12)"),
            Ok(Some("Co-captain (U12)".into()))
        );
        assert_eq!(
            validate_member_tag("Dr. José García"),
            Ok(Some("Dr. José García".into()))
        );
        for intl in ["कोच", "المدرب", "教练", "コーチ", "코치", "Иван"] {
            assert_eq!(validate_member_tag(intl), Ok(Some(intl.into())), "{intl}");
        }
        let max = "é".repeat(crate::model::MEMBER_TAG_LIMIT);
        assert_eq!(validate_member_tag(&max), Ok(Some(max)));
        let over = "é".repeat(crate::model::MEMBER_TAG_LIMIT + 1);
        assert_eq!(validate_member_tag(&over), Err(MemberTagError::TooLong));

        for linked in ["https://example.com", "www.example.com", "team example.com"] {
            assert_eq!(
                validate_member_tag(linked),
                Err(MemberTagError::HasLink),
                "{linked}"
            );
        }
        for checked in ["Verified ✓", "Admin ✔", "Lead ✅", "Done ☑"] {
            assert_eq!(
                validate_member_tag(checked),
                Err(MemberTagError::HasCheckmark),
                "{checked}"
            );
        }
        for control in ["Line 1\nLine 2", "Tab\there", "Line\u{2028}sep"] {
            assert_eq!(
                validate_member_tag(control),
                Err(MemberTagError::HasControlChars),
                "{control}"
            );
        }
    }

    #[test]
    fn member_tag_permissions_and_lookup_follow_group_settings() {
        let mut chat = group(false);
        let ours = ["1@s.whatsapp.net", "100@lid"];
        assert!(
            !chat.can_edit_member_tag(&ours),
            "not offered before metadata says member_tags_enabled"
        );
        assert_eq!(chat.member_tag("1@s.whatsapp.net"), None);
        assert_eq!(chat.own_member_tag(&ours), None);

        let mut tags = std::collections::BTreeMap::new();
        tags.insert("2@s.whatsapp.net".into(), "Coach".into());
        tags.insert("100@lid".into(), "Captain".into());
        tags.insert("3@s.whatsapp.net".into(), String::new());
        chat.group_settings = Some(GroupSettings {
            member_tags_enabled: true,
            member_tags: tags,
            ..GroupSettings::default()
        });
        assert!(chat.can_edit_member_tag(&ours));
        assert_eq!(chat.member_tag("2@s.whatsapp.net"), Some("Coach"));
        assert_eq!(chat.member_tag("3@s.whatsapp.net"), None);
        assert_eq!(chat.own_member_tag(&ours), Some("Captain"));

        assert!(
            !chat.can_edit_member_tag(&["999@s.whatsapp.net"]),
            "non-members cannot edit tags"
        );
        chat.left = true;
        assert!(
            !chat.can_edit_member_tag(&ours),
            "left groups cannot edit tags"
        );

        let direct = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        assert!(!direct.can_edit_member_tag(&ours));

        assert!(
            !Failure::Refused
                .member_tag_message(Locale::English)
                .contains("admin")
        );
    }

    #[test]
    fn display_sanitization_flattens_newlines() {
        assert_eq!(sanitize_member_tag_display("  Team\nLead\t "), "Team Lead");
    }
}
