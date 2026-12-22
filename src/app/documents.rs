//! Documents read in Zeus itself: the Markdown reader's card beside the PDF
//! viewer's, and documents popped out into windows of their own, as a chat
//! pops out (`ui::documents` draws them). A window holds its own viewer, so
//! any number of PDFs and Markdown files can be open at once, and its
//! document's card in the main window flies home as it pops out.

use std::path::{Path, PathBuf};

use super::App;
use crate::model::{Action, ChatId};

/// The most document windows open at once; another closes the oldest.
pub const MAX_DOC_WINDOWS: usize = 8;

/// A document in a window of its own.
pub struct DocWindow {
    pub id: u64,
    pub doc: Doc,
    /// Brought to the front on the next frame.
    pub focus: bool,
}

/// At most eight are open, so the two kinds differing in size costs little.
#[allow(clippy::large_enum_variant)]
pub enum Doc {
    Pdf(crate::pdf::Viewer),
    Markdown(crate::markdown::Reader),
}

impl Doc {
    pub fn path(&self) -> &Path {
        match self {
            Doc::Pdf(viewer) => &viewer.path,
            Doc::Markdown(reader) => &reader.path,
        }
    }

    pub fn chat(&self) -> &str {
        match self {
            Doc::Pdf(viewer) => &viewer.chat,
            Doc::Markdown(reader) => &reader.chat,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Doc::Pdf(viewer) => &viewer.title,
            Doc::Markdown(reader) => &reader.title,
        }
    }

    fn stop(&self) {
        if let Doc::Pdf(viewer) = self {
            viewer.stop();
        }
    }
}

/// What a PDF command asks to be told.
pub enum PdfToast {
    None,
    Copied,
    NothingToCopy,
}

/// Applies a command meant for a PDF viewer to `viewer`: the card's, or a
/// window's.
pub fn pdf_command(
    viewer: &mut crate::pdf::Viewer,
    action: &Action,
    ctx: &egui::Context,
) -> PdfToast {
    match action {
        Action::FindInPdf => {
            if !matches!(viewer.load, crate::pdf::Load::Failed(_)) {
                viewer.search.open = true;
                viewer.search.focus = true;
                viewer.start_text();
            }
        }
        Action::ClosePdfSearch => viewer.close_search(),
        Action::CopyPdfText => {
            if let Some(text) = viewer.copy() {
                if text.is_empty() {
                    return PdfToast::NothingToCopy;
                }
                ctx.copy_text(text);
                return PdfToast::Copied;
            }
        }
        Action::SelectAllPdfText => viewer.select(crate::pdf::Selection::All),
        Action::ZoomPdf(factor) => {
            let zoom = if *factor > 0.0 {
                viewer.zoom * factor
            } else {
                1.0
            };
            viewer.set_zoom(zoom, ctx.input(|input| input.time));
        }
        _ => {}
    }
    PdfToast::None
}

/// File names that read as the document's title when it was sent without
/// one.
fn title_or_name(title: String, path: &Path) -> String {
    if title.trim().is_empty() {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        title
    }
}

impl App {
    pub(crate) fn pdf_toast(&mut self, toast: PdfToast) {
        match toast {
            PdfToast::None => {}
            PdfToast::Copied => self.toast("Copied"),
            PdfToast::NothingToCopy => self.toast(crate::i18n::gettext(
                self.locale,
                "There is no text to copy here",
            )),
        }
    }

    /// Opens a downloaded Markdown document on the reader's card, or in its
    /// default app if it will not read.
    pub(super) fn view_markdown(
        &mut self,
        path: PathBuf,
        title: String,
        office: Option<crate::office::Kind>,
        chat: ChatId,
        message: String,
        ctx: &egui::Context,
    ) {
        let title = title_or_name(title, &path);
        match read(path.clone(), title, office, chat, message, ctx) {
            Ok(reader) => {
                self.markdown_viewer = Some(reader);
                self.markdown_retired = None;
                self.dialog = None;
                self.picker = None;
                ctx.memory_mut(|memory| {
                    if let Some(focused) = memory.focused() {
                        memory.surrender_focus(focused);
                    }
                });
            }
            Err(error) => {
                log::warn!("could not read a Markdown document: {error}");
                self.actions.push(Action::OpenFile(path));
            }
        }
    }

    /// The window already showing `path`, if one does.
    pub(super) fn document_window_of(&self, path: &Path) -> Option<u64> {
        self.doc_windows
            .iter()
            .find(|window| window.doc.path() == path)
            .map(|window| window.id)
    }

    pub(super) fn focus_document_window(&mut self, id: u64) {
        if let Some(window) = self.doc_windows.iter_mut().find(|window| window.id == id) {
            window.focus = true;
        }
    }

    fn next_window(&mut self) -> u64 {
        let id = self.doc_window_next;
        self.doc_window_next += 1;
        id
    }

    fn add_window(&mut self, id: u64, doc: Doc) {
        while self.doc_windows.len() >= MAX_DOC_WINDOWS {
            let oldest = self.doc_windows.remove(0);
            oldest.doc.stop();
        }
        self.doc_windows.push(DocWindow {
            id,
            doc,
            focus: true,
        });
    }

    /// Moves the document on the card into a window of its own, at the
    /// place and zoom it was read at, while the card flies home.
    pub(super) fn pop_out_document(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if let Some(reader) = self.markdown_viewer.take() {
            let id = self.next_window();
            self.add_window(id, Doc::Markdown(reader.for_window(id)));
            self.markdown_retired = Some((now, reader));
            return;
        }
        let Some(viewer) = self.pdf_viewer.take() else {
            return;
        };
        let id = self.next_window();
        match crate::pdf::Viewer::open(
            viewer.path.clone(),
            viewer.title.clone(),
            viewer.chat.clone(),
            viewer.message.clone(),
            ctx,
        ) {
            Ok(mut window) => {
                window.window = Some(id);
                window.zoom = viewer.zoom;
                window.restore = Some(viewer.offset);
                window.search.query = viewer.search.query.clone();
                window.search.open = viewer.search.open;
                if window.search.open {
                    window.start_text();
                }
                self.add_window(id, Doc::Pdf(window));
            }
            Err(error) => {
                log::warn!("could not open a document's window: {error}");
                self.toast("This document could not open in a window");
            }
        }
        viewer.stop();
        if !viewer.pages().is_empty() {
            self.pdf_places
                .insert(viewer.path.clone(), (viewer.offset, viewer.zoom));
        }
        self.pdf_retired = Some((now, viewer));
        self.refocus_composer(ctx);
    }

    /// Opens a downloaded document straight in a window of its own, from the
    /// message's menu. One that reads in neither viewer opens in its default
    /// app.
    pub(super) fn open_document_window(
        &mut self,
        path: PathBuf,
        title: String,
        mime: &str,
        chat: ChatId,
        message: String,
        ctx: &egui::Context,
    ) {
        if let Some(id) = self.document_window_of(&path) {
            self.focus_document_window(id);
            return;
        }
        let title = title_or_name(title, &path);
        let id = self.next_window();
        let office = office_kind(&path, &title, mime);
        let markdown = path.is_file()
            && (crate::markdown::is_markdown(&title, mime)
                || crate::markdown::is_markdown(&path.to_string_lossy(), ""));
        if markdown || office.is_some() {
            match read(path.clone(), title, office, chat, message, ctx) {
                Ok(mut reader) => {
                    reader.window = Some(id);
                    self.add_window(id, Doc::Markdown(reader));
                }
                Err(error) => {
                    log::warn!("could not read a Markdown document: {error}");
                    self.actions.push(Action::OpenFile(path));
                }
            }
            return;
        }
        if !(path.is_file() && crate::pdf::sniff(&path)) {
            self.actions.push(Action::OpenFile(path));
            return;
        }
        match crate::pdf::Viewer::open(path.clone(), title, chat, message, ctx) {
            Ok(mut viewer) => {
                viewer.window = Some(id);
                if let Some(&(offset, zoom)) = self.pdf_places.get(&path) {
                    viewer.zoom = zoom;
                    viewer.restore = Some(offset);
                }
                self.add_window(id, Doc::Pdf(viewer));
            }
            Err(error) => {
                log::warn!("could not read a document: {error}");
                self.actions.push(Action::OpenFile(path));
            }
        }
    }

    pub(super) fn close_document_window(&mut self, id: u64) {
        if let Some(index) = self.doc_windows.iter().position(|window| window.id == id) {
            let window = self.doc_windows.remove(index);
            window.doc.stop();
            if let Doc::Pdf(viewer) = &window.doc
                && !viewer.pages().is_empty()
            {
                self.pdf_places
                    .insert(viewer.path.clone(), (viewer.offset, viewer.zoom));
            }
        }
    }

    /// The chats whose documents are open: on the reader's card or in a
    /// window.
    pub(super) fn document_chats(&self) -> Vec<ChatId> {
        let mut chats: Vec<ChatId> = self
            .doc_windows
            .iter()
            .map(|window| window.doc.chat().to_owned())
            .collect();
        if let Some(reader) = &self.markdown_viewer {
            chats.push(reader.chat.clone());
        }
        chats
    }

    /// Closes the Markdown reader and every document window whose chat
    /// `gone` names: a chat deleted, locked away, or an account leaving.
    pub(super) fn close_documents(&mut self, gone: impl Fn(&str) -> bool) {
        if self
            .markdown_viewer
            .as_ref()
            .is_some_and(|reader| gone(&reader.chat))
        {
            self.markdown_viewer = None;
        }
        let closing: Vec<u64> = self
            .doc_windows
            .iter()
            .filter(|window| gone(window.doc.chat()))
            .map(|window| window.id)
            .collect();
        for id in closing {
            self.close_document_window(id);
        }
    }

    /// Whether `action`, pushed from a document's window, may leave it for
    /// the app. Commands for its own viewer are applied by the window.
    pub fn document_window_allows(action: &Action) -> bool {
        matches!(
            action,
            Action::OpenFile(_)
                | Action::OpenUrl(_)
                | Action::OpenFolder(_)
                | Action::CopyText(_)
                | Action::SaveAttachmentAs { .. }
                | Action::ViewDocument { .. }
                | Action::OpenDocumentWindow { .. }
                | Action::CloseDocumentWindow(_)
        )
    }
}

/// The Office kind of the file at `path`, sent as `title` and `mime`, when
/// the reader reads it.
pub(super) fn office_kind(path: &Path, title: &str, mime: &str) -> Option<crate::office::Kind> {
    if !path.is_file() {
        return None;
    }
    crate::office::kind_of(title, mime)
        .or_else(|| crate::office::kind_of(&path.to_string_lossy(), ""))
}

/// Reads a Markdown file, or an Office file of `office`'s kind, into the
/// reader.
fn read(
    path: PathBuf,
    title: String,
    office: Option<crate::office::Kind>,
    chat: ChatId,
    message: String,
    ctx: &egui::Context,
) -> std::io::Result<crate::markdown::Reader> {
    match office {
        Some(kind) => crate::markdown::Reader::open_office(path, title, chat, message, kind, ctx),
        None => crate::markdown::Reader::open(path, title, chat, message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_falls_back_to_the_file_name() {
        assert_eq!(
            title_or_name("  ".into(), Path::new("/cache/notes.md")),
            "notes.md"
        );
        assert_eq!(title_or_name("Plan".into(), Path::new("/x.md")), "Plan");
    }

    #[test]
    fn a_window_sends_out_only_what_names_its_own_target() {
        assert!(App::document_window_allows(&Action::OpenFile(
            "/a.pdf".into()
        )));
        assert!(!App::document_window_allows(&Action::ClosePdf));
        assert!(!App::document_window_allows(&Action::PopOutDocument));
    }
}
