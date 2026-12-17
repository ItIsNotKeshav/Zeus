//! How long a click on a chat waits for its messages while the worker
//! catches up after a sleep: the messages that came in meanwhile queue as
//! protocol events, and the worker's own follow-ups to them (profile
//! pictures, downloads) as commands ahead of the click.
//!
//! The benchmark is ignored, so it never runs with the suite. Run it alone:
//!
//! ```sh
//! cargo test --lib chat_open_catch_up_bench -- --ignored --nocapture
//! ```
//!
//! `ZAPFAST_BENCH_CHATS`, `ZAPFAST_BENCH_MESSAGES`, `ZAPFAST_BENCH_BACKLOG`
//! (messages waiting) and `ZAPFAST_BENCH_FOLLOW_UPS` (commands waiting)
//! change the size. All the data is synthetic: made-up ids and text.

use super::write_batching::synthetic_history;
use super::*;

fn setting(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// One incoming text in `chat`, as the offline drain hands it over.
fn arrival(chat: &str, n: usize) -> RuntimeEvent {
    let mut message = wa::Message::default();
    message.conversation = Some(format!("caught up while asleep {n}"));
    let info = MessageInfo {
        id: format!("WAKE{n:08}").into(),
        source: MessageSource {
            chat: chat.parse().unwrap(),
            sender: chat.parse().unwrap(),
            ..Default::default()
        },
        timestamp: whatsapp_rust::wacore::time::from_secs(1_800_000_000 + n as i64).unwrap(),
        ..Default::default()
    };
    let inbound = wa_events::InboundMessage::builder()
        .message(Arc::new(message))
        .info(Arc::new(info))
        .build();
    let batch = wa_events::MessageBatch::builder()
        .messages(Arc::from(vec![inbound]))
        .origin(wa_events::BatchOrigin::OfflineDrain)
        .build();
    RuntimeEvent::WhatsApp(Arc::new(wa_events::Event::Messages(batch)))
}

/// Seconds from the click on `open` until its newest page reached the
/// interface, with `backlog` messages and `follow_ups` commands waiting.
/// `priority` sends the click as the interface does now, ahead of the
/// queue; otherwise it joins the end of the command queue, as before.
fn time_open(
    path: &Path,
    chats: &[String],
    open: &str,
    backlog: usize,
    follow_ups: usize,
    priority: bool,
) -> f64 {
    let (mut worker, events, inbox, wa) = super::receipt_tests::worker();
    worker.archive = Archive::open_encrypted_for_test(path, &[7; 32]).unwrap();
    for n in 0..backlog {
        // Spread over the busiest chats, as a night's messages are.
        let chat = &chats[n % 40];
        worker.wa_sender.send(arrival(chat, n)).unwrap();
    }
    for n in 0..follow_ups {
        worker
            .commands
            .send(Command::AvatarFetched {
                id: chats[n % chats.len()].clone(),
                full: false,
                path: None,
            })
            .unwrap();
    }
    let click = Command::LoadChat {
        chat: open.to_owned(),
        before: None,
    };
    let clicked = Instant::now();
    if priority {
        let opens = worker.opens.clone();
        // As `Backend::send` routes it.
        assert!(super::super::ChatOpens::takes(&click));
        opens.push(click);
    } else {
        worker.commands.send(click).unwrap();
    }
    let (done, mut stop) = tokio::sync::oneshot::channel::<f64>();
    let open = open.to_owned();
    let watcher = std::thread::spawn(move || {
        while let Ok(event) = events.recv() {
            if let Event::Messages {
                chat, older: false, ..
            } = &event
                && *chat == open
            {
                let _ = done.send(clicked.elapsed().as_secs_f64());
                return;
            }
        }
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let seconds = runtime.block_on(async move {
        tokio::select! {
            () = serve(worker, inbox, wa) => f64::NAN,
            seconds = &mut stop => seconds.unwrap_or(f64::NAN),
        }
    });
    drop(runtime);
    let _ = watcher.join();
    seconds
}

#[test]
#[ignore = "a benchmark: run alone with --ignored --nocapture"]
fn chat_open_catch_up_bench() {
    let chats = setting("ZAPFAST_BENCH_CHATS", 800);
    let messages = setting("ZAPFAST_BENCH_MESSAGES", 120_000);
    let backlog = setting("ZAPFAST_BENCH_BACKLOG", 3_000);
    let follow_ups = setting("ZAPFAST_BENCH_FOLLOW_UPS", 300);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("archive.db");
    let chunks = synthetic_history(chats, messages, 40);
    let ids: Vec<String> = chunks
        .iter()
        .flat_map(|chunk| &chunk.chats)
        .map(|chat| chat.id.clone())
        .collect();
    {
        let (mut worker, events, _commands, _wa) = super::receipt_tests::worker();
        worker.archive = Archive::open_encrypted_for_test(&path, &[7; 32]).unwrap();
        for chunk in chunks {
            worker.apply_history(chunk, true);
            while events.try_recv().is_ok() {}
        }
    }
    // A quiet chat, away from the ones the backlog lands in.
    let open = ids[ids.len() / 2].clone();
    println!(
        "archive: {chats} chats, {messages} messages, {:.1} MiB; waiting: {backlog} messages, {follow_ups} commands",
        std::fs::metadata(&path).map_or(0, |meta| meta.len()) as f64 / 1_048_576.0
    );
    for (label, backlog, follow_ups) in [
        ("idle", 0, 0),
        ("messages waiting", backlog, 0),
        ("messages and follow-ups waiting", backlog, follow_ups),
    ] {
        for priority in [false, true] {
            let runs: Vec<f64> = (0..3)
                .map(|_| time_open(&path, &ids, &open, backlog, follow_ups, priority))
                .collect();
            let mut sorted = runs.clone();
            sorted.sort_by(f64::total_cmp);
            println!(
                "{label:>32}, {:>14}: median {:>8.1} ms (runs {:?})",
                if priority {
                    "opens first"
                } else {
                    "in queue order"
                },
                sorted[1] * 1000.0,
                runs.iter()
                    .map(|seconds| format!("{:.1}", seconds * 1000.0))
                    .collect::<Vec<_>>(),
            );
        }
    }
}

/// A chat clicked while a history chunk is still being parsed is answered at
/// once, not when the parse ends.
#[tokio::test]
async fn a_chat_opens_while_a_history_chunk_is_parsed() {
    let (mut worker, events, _inbox, _wa) = super::receipt_tests::worker();
    let chat = "fixture@s.whatsapp.net";
    worker.archive.ensure_chat(chat, "Fixture").unwrap();
    worker.opens.push(Command::LoadChat {
        chat: chat.to_owned(),
        before: None,
    });
    let (parsed, parsing) = tokio::sync::oneshot::channel::<()>();
    let answered = async move {
        loop {
            while let Ok(event) = events.try_recv() {
                if matches!(&event, Event::Messages { chat: id, older: false, .. } if id == chat) {
                    // Only now does the parse end.
                    parsed.send(()).unwrap();
                    return;
                }
            }
            tokio::task::yield_now().await;
        }
    };
    let both = async { tokio::join!(worker.serving_chat_opens(parsing), answered).0 };
    tokio::time::timeout(Duration::from_secs(10), both)
        .await
        .expect("the chat waited for the parse")
        .unwrap();
}
