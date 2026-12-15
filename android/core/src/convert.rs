//! Turns WhatsApp protobufs into the flat records the Kotlin side stores.

use whatsapp_rust::prelude::{MessageExt, wa};
use whatsapp_rust::waproto::protobuf::Message as _;

use whatsapp_rust::prelude::Jid;

use crate::{Delivery, Inner, Mention, MessageKind, MessageRecord};

/// What a message shows, read from its unwrapped body.
pub(crate) struct Body {
    pub kind: MessageKind,
    pub text: Option<String>,
    pub mime: Option<String>,
    pub file_name: Option<String>,
    pub seconds: u32,
    pub width: u32,
    pub height: u32,
    pub thumbnail: Option<Vec<u8>>,
    /// The encoded media message, kept so the file can be fetched later.
    pub media: Option<Vec<u8>>,
    pub quoted_id: Option<String>,
    /// Mentioned ids as the wire carries them.
    pub mentions: Vec<String>,
    pub mentions_all: bool,
    pub link_url: Option<String>,
    pub link_title: Option<String>,
    pub link_description: Option<String>,
    pub forwarded: bool,
}

/// The `non_jid_mentions` bit for `@all`.
const MENTION_ALL_FLAG: u32 = 1;

/// The context of whichever visible part `base` carries.
fn context_of(base: &wa::Message) -> Option<&wa::ContextInfo> {
    if let Some(image) = base.image_message.as_option() {
        return image.context_info.as_option();
    }
    if let Some(video) = base
        .video_message
        .as_option()
        .or(base.ptv_message.as_option())
    {
        return video.context_info.as_option();
    }
    if let Some(audio) = base.audio_message.as_option() {
        return audio.context_info.as_option();
    }
    if let Some(document) = base.document_message.as_option() {
        return document.context_info.as_option();
    }
    if let Some(sticker) = base.sticker_message.as_option() {
        return sticker.context_info.as_option();
    }
    if let Some(location) = base.location_message.as_option() {
        return location.context_info.as_option();
    }
    if let Some(contact) = base.contact_message.as_option() {
        return contact.context_info.as_option();
    }
    base.extended_text_message
        .as_option()
        .and_then(|extended| extended.context_info.as_option())
}

fn non_empty(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .filter(|text| !text.trim().is_empty())
        .cloned()
}

fn thumb(bytes: &Option<Vec<u8>>) -> Option<Vec<u8>> {
    bytes.as_ref().filter(|bytes| !bytes.is_empty()).cloned()
}

fn quoted(context: Option<&wa::ContextInfo>) -> Option<String> {
    context.and_then(|context| non_empty(&context.stanza_id))
}

/// Only the media field of a message, so a download never carries the rest.
fn media_only(base: &wa::Message) -> Vec<u8> {
    let mut only = wa::Message::default();
    only.image_message = base.image_message.clone();
    only.video_message = base.video_message.clone();
    only.ptv_message = base.ptv_message.clone();
    only.audio_message = base.audio_message.clone();
    only.document_message = base.document_message.clone();
    only.sticker_message = base.sticker_message.clone();
    only.encode_to_vec()
}

/// Reads the body of `message`, or `None` for protocol traffic that is not a
/// visible message (reactions, edits, deletes, key shares and the like).
pub(crate) fn body(message: &wa::Message) -> Option<Body> {
    let base = message.get_base_message();
    let mut body = Body {
        kind: MessageKind::Text,
        text: None,
        mime: None,
        file_name: None,
        seconds: 0,
        width: 0,
        height: 0,
        thumbnail: None,
        media: None,
        quoted_id: None,
        mentions: Vec::new(),
        mentions_all: false,
        link_url: None,
        link_title: None,
        link_description: None,
        forwarded: false,
    };
    if let Some(context) = context_of(base) {
        body.mentions = context
            .mentioned_jid
            .iter()
            .filter(|id| !id.is_empty())
            .cloned()
            .collect();
        body.mentions_all = context.non_jid_mentions.unwrap_or(0) & MENTION_ALL_FLAG != 0;
        body.forwarded = context.is_forwarded.unwrap_or(false);
    }
    if let Some(image) = base.image_message.as_option() {
        body.kind = MessageKind::Image;
        body.text = non_empty(&image.caption);
        body.mime = non_empty(&image.mimetype);
        body.width = image.width.unwrap_or(0);
        body.height = image.height.unwrap_or(0);
        body.thumbnail = thumb(&image.jpeg_thumbnail);
        body.quoted_id = quoted(image.context_info.as_option());
        body.media = Some(media_only(base));
    } else if let Some(video) = base
        .video_message
        .as_option()
        .or(base.ptv_message.as_option())
    {
        body.kind = if video.gif_playback.unwrap_or(false) {
            MessageKind::Gif
        } else {
            MessageKind::Video
        };
        body.text = non_empty(&video.caption);
        body.mime = non_empty(&video.mimetype);
        body.seconds = video.seconds.unwrap_or(0);
        body.width = video.width.unwrap_or(0);
        body.height = video.height.unwrap_or(0);
        body.thumbnail = thumb(&video.jpeg_thumbnail);
        body.quoted_id = quoted(video.context_info.as_option());
        body.media = Some(media_only(base));
    } else if let Some(audio) = base.audio_message.as_option() {
        body.kind = if audio.ptt.unwrap_or(false) {
            MessageKind::Voice
        } else {
            MessageKind::Audio
        };
        body.mime = non_empty(&audio.mimetype);
        body.seconds = audio.seconds.unwrap_or(0);
        body.quoted_id = quoted(audio.context_info.as_option());
        body.media = Some(media_only(base));
    } else if let Some(document) = base.document_message.as_option() {
        body.kind = MessageKind::Document;
        body.text = non_empty(&document.caption);
        body.mime = non_empty(&document.mimetype);
        body.file_name = non_empty(&document.file_name).or_else(|| non_empty(&document.title));
        body.thumbnail = thumb(&document.jpeg_thumbnail);
        body.quoted_id = quoted(document.context_info.as_option());
        body.media = Some(media_only(base));
    } else if let Some(sticker) = base.sticker_message.as_option() {
        body.kind = MessageKind::Sticker;
        body.mime = non_empty(&sticker.mimetype);
        body.width = sticker.width.unwrap_or(0);
        body.height = sticker.height.unwrap_or(0);
        body.quoted_id = quoted(sticker.context_info.as_option());
        body.media = Some(media_only(base));
    } else if let Some(location) = base.location_message.as_option() {
        body.kind = MessageKind::Location;
        let name = non_empty(&location.name).or_else(|| non_empty(&location.address));
        let at = format!(
            "{:.5}, {:.5}",
            location.degrees_latitude.unwrap_or(0.0),
            location.degrees_longitude.unwrap_or(0.0)
        );
        body.text = Some(match name {
            Some(name) => format!("{name}\n{at}"),
            None => at,
        });
        body.thumbnail = thumb(&location.jpeg_thumbnail);
    } else if let Some(contact) = base.contact_message.as_option() {
        body.kind = MessageKind::Contact;
        body.text = non_empty(&contact.display_name);
    } else if let Some(poll) = base
        .poll_creation_message
        .as_option()
        .or(base.poll_creation_message_v2.as_option())
        .or(base.poll_creation_message_v3.as_option())
    {
        body.kind = MessageKind::Poll;
        let mut text = non_empty(&poll.name).unwrap_or_default();
        for option in &poll.options {
            if let Some(name) = non_empty(&option.option_name) {
                text.push_str("\n• ");
                text.push_str(&name);
            }
        }
        body.text = Some(text);
    } else if let Some(text) = base.text_content() {
        body.kind = MessageKind::Text;
        body.text = Some(text.to_owned());
        body.quoted_id = quoted(
            base.extended_text_message
                .as_option()
                .and_then(|extended| extended.context_info.as_option()),
        );
        if let Some(extended) = base.extended_text_message.as_option() {
            let url = non_empty(&extended.matched_text);
            let title = non_empty(&extended.title);
            if url.is_some() && (title.is_some() || non_empty(&extended.description).is_some()) {
                body.link_url = url;
                body.link_title = title;
                body.link_description = non_empty(&extended.description);
                body.thumbnail = thumb(&extended.jpeg_thumbnail);
            }
        }
    } else if base.protocol_message.as_option().is_some_and(|protocol| {
        protocol.r#type == Some(wa::message::protocol_message::Type::REVOKE)
    }) {
        body.kind = MessageKind::Deleted;
    } else if base.protocol_message.is_set()
        || base.reaction_message.is_set()
        || base.sender_key_distribution_message.is_set()
        || base.message_context_info.is_set() && base.encode_to_vec().len() < 64
        || base.poll_update_message.is_set()
        || base.keep_in_chat_message.is_set()
        || base.pin_in_chat_message.is_set()
        || base.enc_reaction_message.is_set()
    {
        return None;
    } else {
        body.kind = MessageKind::Unsupported;
    }
    Some(body)
}

/// A reaction carried by `message`: the reacted message's id and the emoji
/// (empty when the reaction was taken back).
pub(crate) fn reaction(message: &wa::Message) -> Option<(String, String)> {
    let reaction = message.get_base_message().reaction_message.as_option()?;
    let target = reaction.key.as_option()?.id.clone()?;
    Some((target, reaction.text.clone().unwrap_or_default()))
}

/// The id of the message a delete-for-everyone takes back.
pub(crate) fn revoked(message: &wa::Message) -> Option<String> {
    let protocol = message.get_base_message().protocol_message.as_option()?;
    if protocol.r#type != Some(wa::message::protocol_message::Type::REVOKE) {
        return None;
    }
    protocol.key.as_option()?.id.clone()
}

/// A pin in a chat: the pinned message's id, whether it pins or unpins, and
/// for how many seconds.
pub(crate) fn pinned(message: &wa::Message) -> Option<(String, bool, u32)> {
    let base = message.get_base_message();
    let pin = base.pin_in_chat_message.as_option()?;
    let id = pin
        .key
        .as_option()
        .and_then(|key| key.id.clone())
        .filter(|id| !id.is_empty())?;
    let pinned = !matches!(
        pin.r#type,
        Some(wa::message::pin_in_chat_message::Type::UnpinForAll)
    );
    let duration = base
        .message_context_info
        .as_option()
        .and_then(|context| context.message_add_on_duration_in_secs)
        .unwrap_or(7 * 24 * 3600);
    Some((id, pinned, duration))
}

/// An edit: the edited message's id and its new text.
pub(crate) fn edited(message: &wa::Message) -> Option<(String, String)> {
    let protocol = message.get_base_message().protocol_message.as_option()?;
    if protocol.r#type != Some(wa::message::protocol_message::Type::MESSAGE_EDIT) {
        return None;
    }
    let id = protocol.key.as_option()?.id.clone()?;
    let edited = protocol.edited_message.as_option()?;
    let text = edited
        .text_content()
        .map(str::to_owned)
        .or_else(|| body(edited).and_then(|body| body.text))?;
    Some((id, text))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn record(
    inner: &Inner,
    id: String,
    chat: String,
    sender: String,
    sender_name: Option<String>,
    from_me: bool,
    timestamp: i64,
    body: Body,
    status: Delivery,
) -> MessageRecord {
    MessageRecord {
        id,
        chat,
        sender,
        sender_name,
        from_me,
        timestamp,
        kind: body.kind,
        text: body.text,
        mime: body.mime,
        file_name: body.file_name,
        seconds: body.seconds,
        width: body.width,
        height: body.height,
        thumbnail: body.thumbnail,
        media: body.media,
        quoted_id: body.quoted_id,
        status,
        edited: false,
        mentions: body
            .mentions
            .iter()
            .filter_map(|raw| {
                let jid = raw.parse::<Jid>().ok()?;
                Some(Mention {
                    user: jid.user.to_string(),
                    id: inner.canonical(&jid),
                })
            })
            .collect(),
        mentions_all: body.mentions_all,
        link_url: body.link_url,
        link_title: body.link_title,
        link_description: body.link_description,
        forwarded: body.forwarded,
        starred: false,
    }
}
