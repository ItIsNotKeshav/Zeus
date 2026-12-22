# Media: text, emoji, stickers, video, voice and audio

Read before touching `markup`, `emoji`, `animation`, `video`, `video_send`,
`mp4_guard`, `voice`, `audio` or the picker.

- `src/markup.rs` turns WhatsApp's text markup, links, and mentions into an
  egui `LayoutJob`; `src/emoji.rs` hands emoji to fastframe-emoji, which
  swaps every emoji for a placeholder glyph at layout time and paints the
  platform's picture over it afterwards (Apple Color Emoji, Segoe UI Emoji
  through DirectWrite, or the desktop's bitmap emoji font, with the bundled
  Noto behind them). New pictures are drawn on its worker thread; tests and
  demo builds draw them inside the frame. The interface font is the
  platform's own (`fastframe_fonts::Primary::System`), and Inter in tests.
  fastframe-emoji's `EmojiPlugin` (added in `App::attach`) colours the
  emoji in every other egui text: labels, menus, tooltips, text fields. It
  leaves placeholders and `editor_job` glyphs alone, so the two never paint
  one emoji twice. Message text and chat names still go through
  `widgets::line` / `widgets::rich_text` or `markup::layout`: their
  placeholders keep the emoji-only sizing and let `transcript::refine`
  put copied emoji back.
- `src/animation.rs` plays animated stickers and GIFs: WebP/GIF frames
  decode in-process, and so do MP4s (the `mp4` crate demuxes, `openh264`
  decodes the H.264 WhatsApp uses, samples converted from AVCC to Annex
  B); `ffmpeg` is only a fallback for other codecs. `openh264` compiles
  its C++ from source with the C++ compiler of the host; `nasm` is
  optional and only adds the SIMD paths (the AUR recipes leave it out,
  the build works without it). Frames become textures on the interface
  thread, scaled there to the width they are drawn at on this display (96, 128,
  192, 256 or 320 px, never more; a larger draw decodes again, a smaller one
  reuses what is held), and are dropped when unseen. Still stickers fit from 96 px
  (`image_cache::fit_still_uri`). The sticker picker draws only rows near the
  scroll's view and forgets every texture and frame it loaded when it closes
  (`picker::release_stickers`), because macOS keeps the GPU's high-water mark.
  Profile pictures have a cache of their own (`avatars`), apart from the
  photos' so scrolling past media never evicts them: a frame waits up to 8 ms
  for new ones, and a changed one shows its old picture until it is decoded.
  A paused animation decodes only its
  first frame, the poster, and the rest once it plays: full decodes of a
  picker's paused stickers overran the frame budget and evicted each other.
  Stickers in a chat go through `animation::autoplay`: they loop on their
  own while on screen, in draw order, as long as their frames fit
  `AUTOPLAY_FRAMES` in the pass; the rest of the budget is kept for the one
  under the pointer and the posters, so playing stickers never evict each
  other. The picker and GIFs still play on hover.
  Two decoders run at once; one still running after 10 s gives up its slot.
- Every MP4 header goes through `mp4_guard::read_header`, never
  `mp4::Mp4Reader::read_header` directly: `mp4` 0.14 loops forever on a
  nested box of size 0 or smaller than its header, and the guard walks the
  box tree first and refuses those.
- `src/video.rs` plays other videos inside their message, one at a time,
  with the same `mp4` and `openh264` pieces: a thread decodes from the
  keyframe before the start (openh264 must not flush after each packet or
  B-frames stop it) and streams scaled frames with presentation times; the
  interface thread shows the due frame in one texture. `mp4` reads the AAC
  track too, symphonia's AAC decoder decodes it, and a rodio player on the
  shared output plays it; its
  position steers the clock. The sound track opens on its own thread
  (`spawn_sound`), never on the interface thread. rodio's own MP4 reader (symphonia 0.5's isomp4)
  is not used for it: it refuses WhatsApp's videos, whose `esds` carries a
  custom SLConfigDescriptor (#265). Unsupported formats
  go to the system player. Playback reads a downloaded local file; the 64 MiB
  attachment limit applies only to automatic downloads (`manual: false` on
  `Action::Download`/`Command::Download`), never to a click or a play, and
  not to the video decoder. Every download's deadline grows with its size
  (`attachment_deadline`). `Action::PlayVideo/SeekVideo/ToggleVideoSound` drive
  it; leaving the chat stops it and an unseen video pauses. Round video
  messages (PTV) are `Content::Video { note: true }` and draw as circles.
  `Action::CycleVideoSpeed` (the chip, or S full-window) runs the `Clock` at
  1x, 1.5x or 2x; above 1x the sound is queued through `timestretch::Stream`,
  the voice messages' pitch-keeping stretch run as the sound plays. It holds
  only the frames its next search can reach, never the rest of the track,
  searches on the channels' average and copies every channel, so stereo stays
  stereo. A second heard covers `factor` seconds of video (`sound_position`),
  so the sound keeps steering the clock at any speed.
- `src/video_send.rs` decides how a video file is sent. WhatsApp relays a
  video as uploaded and phones play only H.264 (Baseline, Main or High) with
  AAC in a plain MP4, so `ready` checks the file's boxes itself, moves an
  index (`moov`) at the end to the front, and converts everything else:
  Windows' `MediaTranscoder` first, then `ffmpeg`. What neither converts goes
  as a document and leaves its album. `MediaTranscoder` turns rotated
  pictures upright and reports half an MKV's frame rate (`converted_rate`).
- `src/voice.rs` is the codec for voice messages: OGG/Opus in and out
  (the `ogg` crate for the container, `opus` with libopus bundled and
  built by cmake for the codec, so cmake is a build dependency), plus
  the 64-bar waveform WhatsApp draws and a mono/48 kHz resampler.
  `src/audio.rs` is the sound. Every sound and recording goes through
  fastframe-audio, never rodio's or cpal's own devices: rodio only decodes
  and mixes. `audio/output.rs` keeps one shared output on a thread of its
  own (`open_output` hands out its mixer, to connect rodio players to); it
  pauses while nothing is connected and lets the device go after a long
  pause, so a player is dropped when its sound ends. Its `Mix` renderer
  stands in for fastframe-audio's `MixerRender`, which mixes with rodio 0.21,
  until that follows rodio's newer line. `audio/microphone.rs` is an input
  read without blocking. `main` names the app for volume mixers
  (`fastframe_audio::set_app_info`) before any device opens; a call's own
  speaker and microphone are the "Call" stream with the communication role,
  so the system can lower other sound during a call. `Player` plays one clip at a time (OGG/Opus through
  `voice`, MP3/M4A/WAV through rodio's decoders, decoded on a thread) and
  `Recorder` reads the default microphone on a thread, keeping a loudness
  per 50 ms for the live bars. Linux needs ALSA's and libpipewire's headers
  and clang to build (`libasound2-dev libpipewire-0.3-dev clang
  libclang-dev` on Debian, `alsa-lib pipewire clang` on Arch). `Action::PlayVoice/SeekVoice` drive the player from
  the bubble, and a clip that ends hands its message back
  (`Player::take_finished`) so the app plays the next unheard voice message
  of the same run (`App::next_voice_after`), keeping other apps' media paused
  in between; `StartRecording/CancelRecording/SendRecording` the
  microphone from the composer (the send button is a microphone when there
  is nothing to send); `Command::SendVoice` normalizes
  (`voice::normalize`, quiet takes up to just under full scale, gain
  capped), encodes and sends push-to-talk with the waveform and the reply
  quote if one was open; `Command::MarkPlayed` sends the played receipt
  once per incoming voice message. Own bubbles lay out right-aligned,
  where egui turns `ui.horizontal` right to left: rows like the voice
  player must use an explicit `Layout::left_to_right` at their own width.
  `src/ui/picker.rs` is the emoji/GIF/sticker panel. GIF search uses the
  key from Settings, else one baked in at build time from
  `ZAPFAST_GIPHY_KEY` (`option_env!`); the repository carries none. The
  phone's recently used stickers arrive in `HistorySync.recent_stickers`
  when the device links and live in the archive's `stickers` table as raw
  `StickerMetadata`, fetched when the picker opens. Favourite stickers sync
  both ways through `FavoriteStickerUpdate` and `schemas::FAVORITE_STICKER`;
  `backend/worker/stickers.rs` and `archive/stickers.rs` retain pending local
  changes and recover favourites synced before support was added.
- Document windows (`src/ui/documents.rs`, `src/app/documents.rs`) hold PDF,
  Markdown, text and Office files as tabs in a tree of split panes
  (`src/app/doc_panes.rs`). A pop-out joins the window used last; Shift, the
  message menu's "Open in new window", or a tab dropped outside every window
  opens another. Several documents selected in a chat open as tabs of one
  window (`Action::OpenDocumentsTogether`). The windows wear the frame Zeus
  draws (`ui/frame.rs`), with the top row of tabs as the title bar. Views push `Action::DocumentWindow(DocCommand)`; a pane left
  empty is pruned and a window left empty closes. Dragging a tab between
  windows needs window positions, which Wayland does not give, so the tab's
  menu offers the same moves. A tab hidden for `pdf::REST` lets go of its page
  textures. Demo pages: `document-select`, `document-tabs`, `document-splits`,
  `document-windows` (with `--demo`; `--demo-shot` sees only the main window).
