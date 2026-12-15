//! Reads a history-sync chunk the phone sends after linking.

use whatsapp_rust::prelude::Jid;
use whatsapp_rust::wacore::history_sync::{HistorySyncStream, MAX_DECOMPRESSED};
use whatsapp_rust::wacore_binary::jid::JidExt;

use crate::{ChatRecord, ContactName, Delivery, Inner, MessageRecord, convert};

pub(crate) struct Parsed {
    pub chats: Vec<ChatRecord>,
    pub messages: Vec<MessageRecord>,
    pub names: Vec<ContactName>,
    /// Per chat, whether the phone holds older messages, when it says.
    pub more: Vec<(String, Option<bool>)>,
}

fn status_of(status: Option<i32>) -> Delivery {
    // WebMessageInfo.Status: ERROR 0, PENDING 1, SERVER_ACK 2,
    // DELIVERY_ACK 3, READ 4, PLAYED 5.
    match status {
        Some(0) => Delivery::Failed,
        Some(1) => Delivery::Pending,
        Some(2) => Delivery::Sent,
        Some(3) => Delivery::Delivered,
        Some(4) => Delivery::Read,
        Some(5) => Delivery::Played,
        _ => Delivery::Sent,
    }
}

pub(crate) fn parse(compressed: &[u8], inner: &Inner) -> Result<Parsed, String> {
    let mut stream = HistorySyncStream::new(compressed, MAX_DECOMPRESSED);
    let mut conversations = Vec::new();
    while let Some(conversation) = stream.next_conversation().map_err(|e| e.to_string())? {
        if let (Some(lid), Some(pn)) = (&conversation.lid_jid, &conversation.pn_jid)
            && let (Ok(lid), Ok(pn)) = (lid.parse::<Jid>(), pn.parse::<Jid>())
        {
            inner.learn_lid(&lid, &pn);
        }
        conversations.push(conversation);
    }
    let remainder = stream.remainder().map_err(|e| e.to_string())?;
    for mapping in &remainder.phone_number_to_lid_mappings {
        if let (Some(lid), Some(pn)) = (&mapping.lid_jid, &mapping.pn_jid)
            && let (Ok(lid), Ok(pn)) = (lid.parse::<Jid>(), pn.parse::<Jid>())
        {
            inner.learn_lid(&lid, &pn);
        }
    }
    let mut names = Vec::new();
    for entry in &remainder.pushnames {
        if let (Some(id), Some(name)) = (&entry.id, &entry.pushname)
            && let Ok(jid) = id.parse::<Jid>()
            && !name.trim().is_empty()
        {
            names.push(ContactName {
                id: inner.canonical(&jid),
                name: name.clone(),
            });
        }
    }

    let me = inner.me.lock().unwrap().clone().unwrap_or_default();
    let mut chats = Vec::new();
    let mut messages = Vec::new();
    let mut more_on_phone = Vec::new();
    for conversation in conversations {
        let Ok(jid) = conversation.id.parse::<Jid>() else {
            continue;
        };
        if jid.is_status_broadcast() {
            continue;
        }
        let chat = inner.canonical(&jid);
        let mut newest = conversation
            .conversation_timestamp
            .or(conversation.last_msg_timestamp)
            .unwrap_or(0) as i64;
        for entry in &conversation.messages {
            let Some(info) = entry.message.as_option() else {
                continue;
            };
            let Some(key) = info.key.as_option() else {
                continue;
            };
            let Some(id) = key.id.clone().filter(|id| !id.is_empty()) else {
                continue;
            };
            let Some(message) = info.message.as_option() else {
                continue;
            };
            let Some(body) = convert::body(message) else {
                continue;
            };
            let from_me = key.from_me.unwrap_or(false);
            let timestamp = info.message_timestamp.unwrap_or(0) as i64;
            newest = newest.max(timestamp);
            let sender = if from_me {
                me.clone()
            } else {
                key.participant
                    .as_deref()
                    .or(info.participant.as_deref())
                    .and_then(|id| id.parse::<Jid>().ok())
                    .map(|jid| inner.canonical(&jid))
                    .unwrap_or_else(|| chat.clone())
            };
            let mut record = convert::record(
                inner,
                id,
                chat.clone(),
                sender,
                info.push_name.clone().filter(|name| !name.is_empty()),
                from_me,
                timestamp,
                body,
                if from_me {
                    status_of(info.status.map(|status| status as i32))
                } else {
                    Delivery::None
                },
            );
            record.starred = info.starred.unwrap_or(false);
            if info.message_stub_type.is_some() && record.text.is_none() {
                record.kind = crate::MessageKind::Unsupported;
            }
            messages.push(record);
        }
        {
            use whatsapp_rust::prelude::wa::conversation::EndOfHistoryTransferType as End;
            let more = conversation
                .end_of_history_transfer_type
                .and_then(|end| match end {
                    End::COMPLETE_BUT_MORE_MESSAGES_REMAIN_ON_PRIMARY
                    | End::COMPLETE_ON_DEMAND_SYNC_BUT_MORE_MSG_REMAIN_ON_PRIMARY => Some(true),
                    End::COMPLETE_AND_NO_MORE_MESSAGE_REMAIN_ON_PRIMARY
                    | End::COMPLETE_ON_DEMAND_SYNC_WITH_MORE_MSG_ON_PRIMARY_BUT_NO_ACCESS => {
                        Some(false)
                    }
                    _ => None,
                });
            more_on_phone.push((chat.clone(), more));
        }
        let name = conversation
            .name
            .clone()
            .or(conversation.display_name.clone())
            .filter(|name| !name.trim().is_empty());
        chats.push(ChatRecord {
            is_group: jid.is_group(),
            id: chat,
            name,
            timestamp: newest,
            unread: conversation.unread_count.unwrap_or(0),
            archived: conversation.archived.unwrap_or(false),
            pinned: conversation.pinned.unwrap_or(0) > 0,
            muted_until: conversation.mute_end_time.unwrap_or(0) as i64,
        });
    }
    Ok(Parsed {
        chats,
        messages,
        names,
        more: more_on_phone,
    })
}
