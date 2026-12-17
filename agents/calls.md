# Calls

Read before touching `src/calls*`, `src/call_*`, `src/camera.rs`,
`src/video_rate.rs`, `backend/worker/calls.rs` or `app/calls.rs`.

- Calls use whatsapp-rust's `voip` feature (`Client::voip()`): signaling,
  keys, the relay transport and the codecs are the library's, never ours.
  `src/calls.rs` is one call's phase machine, fed only by the protocol's own
  stanzas and media events (a relay alone is not an answered call). The one
  local phase is `Placing`: the window draws it ("Connecting…") the moment a
  call button is pressed, under a generation it takes from
  `calls::next_generation` and hands the worker in `Command::StartCall`, with
  a cancel flag that keeps a call hung up while placing from being offered;
  every way placing stops short answers with that generation failed. Ringing
  is the peer's `<preaccept>`. A call hung up or declined here leaves the
  screen at once, any other end after `CALL_FAREWELL` (1.5 s).
  `src/call_tones.rs` synthesises the ETSI ringback (while `Ringing`) and
  the incoming ringtone (while the call's notification may sound) on the
  default output, and only tracks them in tests and demos;
  `src/call_audio.rs` bridges the engine's 16 kHz frames to a
  fastframe-audio microphone and a speaker output of the call's own behind
  stable channels, so a device change rebinds a stream instead of the call;
  its pickers list and open devices by the system's id (`DeviceId`).
  `call_audio/echo.rs` cancels the speaker's echo from the microphone through
  `call_audio/chain.rs`: sonora's high-pass filter, WebRTC's AEC3
  (`sonora-aec3`'s block processor, driven directly and framed as sonora's
  wrapper frames it, because sonora's pipeline takes no AEC3 configuration),
  then sonora's pipeline for noise suppression and AGC2 only; all Rust, no
  C++ or system library. AEC3 runs `chain::tuned`: a 60-block main filter and
  an adaptive reverberation model starting at a one-second tail
  (`ep_strength.default_len = -0.985`), measured on a recording of desk
  speakers in an untreated room (11 dB of echo removed with the stock
  settings, 26 with these); a fixed long tail instead suppressed double talk
  in a synthetic reverberant room. The call's `MixOutput` hands every block
  it plays to a `Monitor` (`echo::Tap`) that mixes it mono into an `rtrb`
  ring on the audio thread, never waiting or allocating, and the microphone's
  reading thread drains it and runs both sides in 10 ms chunks at 16 kHz
  before packing the engine's frames. The reference is taken as played, not
  as the engine queued it, so the queue's depth never shifts the alignment;
  the devices' reported latencies are only AEC3's starting hint, and it finds
  the delay itself (within about 600 ms), so the microphone's reader never
  waits for the engine: `call_audio::offer` lets the oldest queued frame go
  instead, or a call answered before its media is up leaves the microphone a
  second behind and the canceller cancels nothing. One `FarEnd` per call
  links the two sides across device changes.
  `ZAPFAST_CALL_AUDIO_DUMP=<folder>` (`call_audio/dump.rs`, never by
  default) writes each microphone stream's reference, raw microphone and
  output as 16 kHz float WAV in the canceller's 10 ms chunks, plus the order
  they were fed in; `examples/aec_replay.rs` replays one exactly (a test
  checks it is sample for sample) with other AEC3 settings (`--set`, by
  `chain::apply_setting`'s names), scores far-end-only seconds and a voice
  mixed in, and measures the true echo delay by cross-correlation. Recordings
  are real voices and never enter the repository:
  `ZAPFAST_ECHO_RECORDING=<…-reference.wav>` runs the recorded-room test on
  one, which passes untouched without it. AGC2 applies digital gain only, from 0 up to 20 dB (normalize's
  cap), never the system's microphone volume. Headphones need no setting:
  AEC3's transparent mode stops suppressing when it hears no echo. `backend/worker/calls.rs` owns at most one
  call per account; the window (`app/calls.rs`) holds one call across all
  accounts with its `AccountId`, routes call actions to that account's
  backend, and declines another account's offer while one is up.
  Picture in picture is `ui/call_pip.rs`, an immediate egui viewport
  (`zeus-call-pip`): borderless, always on top, 16:9, with no button that
  opens it. Its state is `App::call_pip` (`CallPip { auto }`), applied in
  `app/calls.rs`: the red button asks in the PiP window before pushing
  `Action::HangupCall`, `Action::CloseCallPip` (yellow) leaves the call in the
  strip, and `Action::ExpandCallPip` (green) returns to the call screen in the
  main window (not OS full screen). `tick_call` opens it (`CallPip { auto: true }`) when the root
  window's focus goes from true to false over an open call surface of a live
  video call, and closes it when the call is no longer live, rings, is
  private, or the app locks. Nothing docks it when focus returns.
  Group calls are experimental: `calls::GROUP_CALLS_ENABLED` is `true` since
  0.20. A three-person test carried audio every way and video both ways, but
  our video froze every few seconds, since the library sends video FEC in
  1:1 calls only (a guessed hop-by-hop group FEC, whatsapp-rust branch
  `voip-group-video-fec`, made the SFU drop our media altogether). The switch
  stays, kept compiling and tested both ways
  (`calls::override_group_calls` sets it per test thread). Read it through
  `calls::group_calls_enabled()`. While it is off a group has no call
  button and no call back (`ui::conversation::callable`, `call_menu`, the
  Calls page row), a clicked call link toasts `calls::CALL_LINKS_OFF`, and
  the worker refuses a group `StartCall` or `JoinCallLink`. An incoming
  group offer never becomes `Worker::call`: `ring_on_phone_only` keeps it in
  `Worker::phone_only_calls`, sends WhatsApp nothing (not even while busy),
  so the phone keeps ringing, and emits `Event::PhoneOnlyCall`, which
  `App::handle_phone_only_call` shows as a notification and toast saying
  who is calling which group and to answer on the phone. Its end
  (signaling, `MissedCall`, `CallEndedElsewhere`) files it in the group
  through `file_finished_call`, as a call that rang here would be, and
  takes the notification back. Turning the constant on restores all of it.
  Group calls: an offer carrying a roster (`IncomingCall::group`) or a `group-jid`
  rings under its group (a call among several people with no group, under its
  creator's chat), named by `chat_title_of` with the member who rang, and is
  answered through the same `voip().accept`, which joins the shared relay and
  epoch key; the library mixes everyone's audio into the one speaker stream.
  `calls::GroupRoster` keeps the newest roster snapshot by transaction
  (`CallAction::GroupUpdate` while ringing, `CallEvent::GroupUpdated` once up),
  and one member's `<reject>` never ends the call. The worker files roster ids
  under canonical chat ids and drops our own entry (`canonical_call`), and the
  call's entry goes in the group under the member who rang. The library
  reports no per-person speaking level or mute, so the tiles show neither.
  Group video frames name their sender (`VideoFrame::sender`):
  `decode_remote` keeps a decoder per sender (`MAX_REMOTE_STREAMS`, the oldest
  let go), converts at tile size, and `VideoTick::RemoteFrom` reaches the
  window as `Event::CallVideo { from }` under the member's chat id;
  `Participant::video` follows their first frame, their own video state and
  the roster. We have a tile of our own in the grid (`App::call_self`): our
  camera, else our photo, with a muted sign when we are muted, and
  `request_peer_keyframe` does nothing in a group call. A call link
  (`safety::call_link`, `/voice/`, `/audio/` or `/video/`) clicked in a message
  is joined with `voip().call_link(token, ..)` on a task of its own, since the
  waiting room may hold it indefinitely; its answer returns as
  `CallRuntimeEvent::LinkJoined`, and hanging up aborts it. Such a call has an
  empty chat and `GroupCall::link`, and its local entry is filed under
  `model::CALL_LINK_CHAT`, an id no chat has: it reaches the Calls page
  (`Event::CallLog`) and nothing else, and its row there opens nothing. The library has no
  way to join a group's ongoing call uninvited, so there is no Join banner.
  A group's header has the call buttons a person's has: `Command::StartCall`
  on a group chat goes to `Worker::start_group_call`, which starts the call
  bound to the group (`voip().group_call_by_id(..)`, with video when asked) on
  a task of its own, since the library returns only after the call service's
  ack and the relay; its answer returns as `CallRuntimeEvent::GroupStarted`.
  The window draws it as the group's call from `Placing`; it reads Calling
  (`Dialing`) until someone but us joins the roster (`GroupRoster::own`), then
  goes active once the media is up. WhatsApp gates group calls from linked
  devices per account (`enable_web_group_calling`, logged once per connection
  and at each start) and refuses an offer with 427 ("group call not enabled")
  where it is off. The button is offered either way. whatsapp-rust does not
  report that code: the 427 ack's `group_info` lacks the counters it requires,
  so it fails as a call-service response error, which `calls::GroupRefusal`
  reads as the 427 when the gate is off or the library names the code. Then
  the window says `calls::GROUP_CALLS_NOT_ENABLED` (someone else in the group
  can call it, and the call is answered here); other failures stay generic.
  A group's voice call cannot gain video. Call
  updates are withheld during privacy recovery like other private content,
  and a locked chat's call shows only "Locked chat" until its folder opens.
  Calls open the microphone Settings picked (`Settings::microphone`, sent to
  every backend as `Command::SetCallInput`, checked against the machine by
  `InputPreferences::resolve`; voice messages record from it too) and the
  system default speaker; the call screen's pickers apply to the running call
  only and are not saved. Push to talk (`src/voice_input.rs`) is read from the
  window's keys (`ui::keys::push_to_talk`) and the call screen's talk button;
  only whether it is held goes to the call's backend (`SetCallTalking`), which
  feeds the engine zeroed frames (`AudioInput::set_open`) and tells the peer
  nothing, unlike mute. Each call starts closed. Video: `src/camera.rs` reads
  cameras through linuxvideo on Linux (pure Rust, no build-time bindings) and
  nokhwa on macOS and Windows, converts every layout to YUV 4:2:0, and the
  call's capture thread encodes it with openh264 (Constrained Baseline, 720p
  at most, 25 fps) into the library's timed `VideoSource`. `src/video_rate.rs`
  adapts the bitrate (from 700 kbit/s) and the step of size and frame rate
  (480p, 540p and 720p, all at 25 fps, preferring motion to size) to the peer's RTCP loss, its REMB, dropped video,
  queue delay (the round trip from its reports' LSR/DLSR above the call's
  shortest, since a deep buffer holds seconds before it loses), and the rate
  the peer receives (word 5 of WhatsApp's 24-byte extension to its video
  report block; below 75% of what the encoder made over the last few seconds,
  never the rate, which a calm picture stays well under, it caps us at 90% of it, once word 0, the
  bytes received, passes 500 kB, since it starts from nothing), and climbs
  quickly back only to just under where loss was last reported, slowly past it;
  loss from 2% to 10%, and each keyframe request, hold it from rising for
  `CONGESTION_HOLD` without cutting it (an iPhone asks once near the start of
  a clean call too);
  keyframes go out every five seconds unasked, and on the peer's request. In a
  1:1 call the library sends XOR repair packets (FEC) beside the video, which an
  iPhone relies on since it never NACKs; the rate chosen is the total on the
  wire, so each heartbeat measures FEC's bytes against the video sent
  (`RateControl::on_fec_sent`, `MediaStats::video_fec_bytes_sent`) and the
  encoder's target leaves room for them. The
  call's heartbeat logs both directions' frame counts, keyframes and decode
  failures, and the peer's H.264 profile (`src/call_diag.rs`);
  `ZAPFAST_CALL_VIDEO_DUMP=<folder>` writes both directions' access units as
  raw H.264 for offline analysis, never by default. `ZAPFAST_MEMORY_LOG=1`
  (`src/memory.rs`, never by default) logs process RSS, egui's texture count
  and image-loader bytes, the image cache's length, resident animation frames,
  and each account's loaded conversations and messages, once a minute on a
  frame that is already running. The camera is thinned to every nth frame of its measured rate and
  stamped from capture time, never thinned by elapsed time; the peer's access
  units decode on a thread of their own and reach the window as
  `Event::CallVideo` frames. openh264 decodes a picture whose reference was
  lost into smeared blocks without an error, so `call_video_loss::LossWatch`
  reads each slice's `frame_num`: on a gap in a 1:1 call the last good picture
  stays up and a keyframe is asked for at once (`VideoTick::Frozen`,
  `KeyframeUrgency::Immediate`). Every picture still decodes; the hold ends at
  the next IDR or after `FREEZE_LIMIT` (1 s), when the live, damaged picture
  shows and a keyframe is asked for each second until one comes
  (`call_video_loss::Recovery`). A camera that cannot open leaves a video call
  receive-only rather than refusing it. Call history is `Content::Call`
  messages: the phone's own `callLogMessage`s and `CALL_MISSED_*` stubs, plus
  local entries (ids prefixed `CALL_ENTRY_PREFIX`) for calls made here,
  `MissedCall`, `CallLogSync` and `CallLogHistory`. A local entry is skipped
  when the chat already has a call the same way within `CALL_ENTRY_WINDOW`,
  and the phone's own message, filed later, retires it
  (`retire_local_call_twins`); local entries are never sent, read-receipted, reacted to or forwarded. The
  Calls page reads `archive::call_log` per account.
