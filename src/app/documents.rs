//! Documents read in Zeus itself: the Markdown reader's card beside the PDF
//! viewer's, and documents popped out into windows of their own
//! (`ui::documents` draws them). A pop-out window holds tabs, and can be split
//! into panes with tabs of their own (`app::doc_panes`); what is popped out
//! next joins the window used last, and a second window opens when asked for,
//! or when a tab is dragged out of the first. Each tab holds its own viewer,
//! so any number of PDFs, Markdown and Office files can be open at once, and
//! a document's card in the main window flies home as it pops out.

use std::path::{Path, PathBuf};

use egui::{Pos2, Vec2, vec2};

use super::App;
pub use super::doc_panes::{Edge, GAP, Grip, MIN_PANE, Node, Pane, Tab};
use crate::model::{Action, ChatDocument, ChatId};

/// The most document windows open at once; past them, a document joins the
/// window used last.
pub const MAX_DOC_WINDOWS: usize = 8;
/// The most tabs open at once, in every window together; another closes the
/// oldest that is not on show.
pub const MAX_DOC_TABS: usize = 32;

/// A window's first size, by the document it opens with.
const PDF_SIZE: Vec2 = vec2(820.0, 980.0);
const MARKDOWN_SIZE: Vec2 = vec2(860.0, 920.0);

/// A window of documents popped out of the main one.
pub struct DocWindow {
    pub id: u64,
    pub root: Node<Doc>,
    /// The pane that has the keyboard, and takes what is popped out next.
    pub pane: u64,
    /// Brought to the front on the next frame.
    pub focus: bool,
    /// Its first size, and place where a tab was dropped to make it.
    pub size: Vec2,
    pub at: Option<Pos2>,
    /// The pane split off last and the edge it grows from.
    pub arrived: Option<(u64, Edge)>,
    pub(crate) view: crate::ui::documents::WindowView,
}

impl DocWindow {
    fn new(id: u64, pane: u64, tab: Tab<Doc>, at: Option<Pos2>) -> Self {
        Self {
            id,
            pane,
            focus: true,
            size: match tab.doc {
                Doc::Pdf(_) => PDF_SIZE,
                Doc::Markdown(_) => MARKDOWN_SIZE,
            },
            at,
            arrived: None,
            view: Default::default(),
            root: Node::Pane(Pane::new(pane, tab)),
        }
    }

    /// How many tabs all its panes hold.
    pub fn count(&self) -> usize {
        self.root.panes().iter().map(|pane| pane.tabs.len()).sum()
    }

    pub fn holds(&self, tab: u64) -> bool {
        self.pane_of(tab).is_some()
    }

    fn pane_of(&self, tab: u64) -> Option<u64> {
        self.root
            .panes()
            .into_iter()
            .find(|pane| pane.position(tab).is_some())
            .map(|pane| pane.id)
    }

    /// The pane that has the keyboard, or the first where that one has gone.
    pub fn focused(&self) -> Option<&Pane<Doc>> {
        let panes = self.root.panes();
        panes
            .iter()
            .find(|pane| pane.id == self.pane)
            .or(panes.first())
            .copied()
    }

    /// Lets go of empty panes, the keyboard going to one that is left.
    /// Returns false when the window is empty.
    fn settle(&mut self) -> bool {
        let left = self.root.prune();
        self.pane = self.focused().map_or(0, |pane| pane.id);
        left
    }

    /// Shows a tab it holds and gives its pane the keyboard.
    pub fn show(&mut self, tab: u64) {
        if let Some(id) = self.pane_of(tab) {
            self.pane = id;
            if let Some(pane) = self.root.pane_mut(id) {
                pane.active = tab;
            }
        }
    }
}

/// What a document window asks for, applied once every window is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DocCommand {
    CloseWindow(u64),
    CloseTab(u64),
    /// Closes the other tabs of this one's pane.
    CloseOthers(u64),
    /// Shows a tab, bringing its window to the front.
    Show(u64),
    /// Opens the tab's document a second time in a new pane beside it.
    Split {
        tab: u64,
        edge: Edge,
    },
    Move {
        tab: u64,
        to: Spot,
    },
}

/// Where a tab can go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// Into a pane's row of tabs, at a place counted without the tab itself.
    Tabs {
        window: u64,
        pane: u64,
        index: usize,
    },
    /// Into a new pane on the edge of one.
    Edge { window: u64, pane: u64, edge: Edge },
    /// Into a window of its own, with its corner here where it was dropped.
    Window { at: Option<Pos2> },
}

/// Few are open at once, so the two kinds differing in size costs little.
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
        match read(path.clone(), title, office, chat, message, true, ctx) {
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

    /// The tab already showing `path`, if one does.
    pub(super) fn document_tab_of(&self, path: &Path) -> Option<u64> {
        self.doc_windows
            .iter()
            .flat_map(|window| window.root.panes())
            .flat_map(|pane| &pane.tabs)
            .find(|tab| tab.doc.path() == path)
            .map(|tab| tab.id)
    }

    /// Shows a tab and brings its window to the front.
    pub(super) fn show_document_tab(&mut self, tab: u64) {
        if let Some(window) = self.doc_windows.iter_mut().find(|window| window.holds(tab)) {
            window.show(tab);
            window.focus = true;
            self.doc_window_last = window.id;
        }
    }

    /// The number the next document tab, window or pane will take.
    #[cfg(any(test, feature = "demo"))]
    pub(crate) fn next_document_number(&self) -> u64 {
        self.doc_window_next
    }

    /// The next number for a document's window, pane, split or tab.
    fn next_doc_id(&mut self) -> u64 {
        let id = self.doc_window_next;
        self.doc_window_next += 1;
        id
    }

    /// Opens `doc` as tab `id`: beside the tab on show in the window used
    /// last, or in a window of its own when `new_window` asks for one or none
    /// is open.
    fn add_document(&mut self, id: u64, doc: Doc, new_window: bool) {
        self.trim_document_tabs(None);
        let tab = Tab { id, doc };
        let open = self.doc_windows.len();
        let last = self
            .doc_windows
            .iter()
            .position(|window| window.id == self.doc_window_last)
            .or(open.checked_sub(1))
            .filter(|_| !new_window || open >= MAX_DOC_WINDOWS);
        let Some(last) = last else {
            self.add_window(tab, None);
            return;
        };
        let window = &mut self.doc_windows[last];
        window.focus = true;
        let id = window.focused().map_or(0, |pane| pane.id);
        if let Some(pane) = window.root.pane_mut(id) {
            let after = pane.position(pane.active).map_or(0, |at| at + 1);
            pane.insert(after, tab);
        }
    }

    fn add_window(&mut self, tab: Tab<Doc>, at: Option<Pos2>) {
        let (id, pane) = (self.next_doc_id(), self.next_doc_id());
        self.doc_windows.push(DocWindow::new(id, pane, tab, at));
        self.doc_window_last = id;
    }

    /// Makes room for one more tab: past [`MAX_DOC_TABS`] the oldest goes,
    /// one not on show if there is any. `keep` stays whatever its age.
    fn trim_document_tabs(&mut self, keep: Option<u64>) {
        while self.doc_windows.iter().map(DocWindow::count).sum::<usize>() >= MAX_DOC_TABS {
            let oldest = self
                .doc_windows
                .iter()
                .flat_map(|window| window.root.panes())
                .flat_map(|pane| pane.tabs.iter().map(|tab| (tab.id == pane.active, tab.id)))
                .filter(|(_, tab)| Some(*tab) != keep)
                .min();
            let Some((_, tab)) = oldest else { return };
            self.close_document_tab(tab);
        }
    }

    /// A second viewer of the document `doc` shows, at the same place and
    /// zoom, for tab `id`.
    fn copy_document(doc: &Doc, id: u64, ctx: &egui::Context) -> std::io::Result<Doc> {
        match doc {
            Doc::Markdown(reader) => Ok(Doc::Markdown(reader.for_window(id))),
            Doc::Pdf(viewer) => Self::copy_pdf(viewer, id, ctx).map(Doc::Pdf),
        }
    }

    fn copy_pdf(
        viewer: &crate::pdf::Viewer,
        id: u64,
        ctx: &egui::Context,
    ) -> std::io::Result<crate::pdf::Viewer> {
        let mut copy = crate::pdf::Viewer::open(
            viewer.path.clone(),
            viewer.title.clone(),
            viewer.chat.clone(),
            viewer.message.clone(),
            ctx,
        )?;
        copy.window = Some(id);
        copy.zoom = viewer.zoom;
        copy.restore = Some(viewer.offset);
        copy.laid_width = viewer.laid_width;
        copy.search.query = viewer.search.query.clone();
        copy.search.open = viewer.search.open;
        if copy.search.open {
            copy.start_text();
        }
        Ok(copy)
    }

    /// Moves the document on the card into a tab, at the place and zoom it
    /// was read at, while the card flies home: in the pop-out window used
    /// last, or in a new one when none is open or Shift is held.
    pub(super) fn pop_out_document(&mut self, ctx: &egui::Context) {
        let (now, new_window) = ctx.input(|input| (input.time, input.modifiers.shift));
        if let Some(reader) = self.markdown_viewer.take() {
            let id = self.next_doc_id();
            self.add_document(id, Doc::Markdown(reader.for_window(id)), new_window);
            self.markdown_retired = Some((now, reader));
            return;
        }
        let Some(viewer) = self.pdf_viewer.take() else {
            return;
        };
        let id = self.next_doc_id();
        match Self::copy_pdf(&viewer, id, ctx) {
            Ok(copy) => self.add_document(id, Doc::Pdf(copy), new_window),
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

    /// Opens a downloaded document straight in a tab, from the message's menu
    /// or a link in another tab: in the window used last, or in one of its
    /// own (`new_window`). One that reads in neither viewer opens in its
    /// default app. `wait` is for the document about to be on show
    /// ([`read`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_document_window(
        &mut self,
        path: PathBuf,
        title: String,
        mime: &str,
        chat: ChatId,
        message: String,
        new_window: bool,
        wait: bool,
        ctx: &egui::Context,
    ) {
        if let Some(tab) = self.document_tab_of(&path) {
            if new_window {
                self.move_document_tab(tab, Spot::Window { at: None }, ctx);
            }
            self.show_document_tab(tab);
            return;
        }
        let title = title_or_name(title, &path);
        let id = self.next_doc_id();
        let office = office_kind(&path, &title, mime);
        let markdown = path.is_file()
            && (crate::markdown::is_markdown(&title, mime)
                || crate::markdown::is_markdown(&path.to_string_lossy(), ""));
        let doc = if markdown || office.is_some() {
            read(path.clone(), title, office, chat, message, wait, ctx).map(|mut reader| {
                reader.window = Some(id);
                Doc::Markdown(reader)
            })
        } else if path.is_file() && crate::pdf::sniff(&path) {
            crate::pdf::Viewer::open(path.clone(), title, chat, message, ctx).map(|mut viewer| {
                viewer.window = Some(id);
                if let Some(&(offset, zoom)) = self.pdf_places.get(&path) {
                    viewer.zoom = zoom;
                    viewer.restore = Some(offset);
                }
                Doc::Pdf(viewer)
            })
        } else {
            self.actions.push(Action::OpenFile(path));
            return;
        };
        match doc {
            Ok(doc) => self.add_document(id, doc, new_window),
            Err(error) => {
                log::warn!("could not read a document: {error}");
                self.actions.push(Action::OpenFile(path));
            }
        }
    }

    /// Opens documents picked in a chat as tabs of one window, in the order
    /// given, and shows the first. One already open in another window joins
    /// them.
    pub(super) fn open_documents_together(
        &mut self,
        chat: &str,
        documents: Vec<ChatDocument>,
        new_window: bool,
        ctx: &egui::Context,
    ) {
        let mut first = None;
        // Past the most tabs that open, each would only close one before it.
        for document in documents.into_iter().take(MAX_DOC_TABS) {
            self.open_document_window(
                document.path.clone(),
                document.title,
                &document.mime,
                chat.to_owned(),
                document.message,
                new_window && first.is_none(),
                // Only the first is on show.
                first.is_none(),
                ctx,
            );
            let Some(tab) = self.document_tab_of(&document.path) else {
                // It went to its default app instead.
                continue;
            };
            let Some(first) = first else {
                first = Some(tab);
                continue;
            };
            let home = self
                .doc_windows
                .iter()
                .find_map(|window| Some((window.id, window.pane_of(first)?)));
            if let Some((window, pane)) = home
                && !self
                    .doc_windows
                    .iter()
                    .any(|held| held.id == window && held.holds(tab))
            {
                let index = usize::MAX;
                let to = Spot::Tabs {
                    window,
                    pane,
                    index,
                };
                self.move_document_tab(tab, to, ctx);
            }
        }
        if let Some(first) = first {
            self.show_document_tab(first);
        }
    }

    /// Applies what a document window asked for.
    pub(super) fn document_window_command(&mut self, command: DocCommand, ctx: &egui::Context) {
        match command {
            DocCommand::CloseWindow(id) => {
                let tabs: Vec<u64> = self
                    .doc_windows
                    .iter()
                    .filter(|window| window.id == id)
                    .flat_map(|window| window.root.panes())
                    .flat_map(|pane| pane.tabs.iter().map(|tab| tab.id))
                    .collect();
                for tab in tabs {
                    self.close_document_tab(tab);
                }
            }
            DocCommand::CloseTab(tab) => self.close_document_tab(tab),
            DocCommand::CloseOthers(tab) => {
                let others: Vec<u64> = self
                    .doc_windows
                    .iter()
                    .flat_map(|window| window.root.panes())
                    .filter(|pane| pane.position(tab).is_some())
                    .flat_map(|pane| pane.tabs.iter().map(|held| held.id))
                    .filter(|held| *held != tab)
                    .collect();
                for other in others {
                    self.close_document_tab(other);
                }
            }
            DocCommand::Show(tab) => self.show_document_tab(tab),
            DocCommand::Split { tab, edge } => self.split_document_tab(tab, edge, ctx),
            DocCommand::Move { tab, to } => self.move_document_tab(tab, to, ctx),
        }
    }

    fn split_document_tab(&mut self, tab: u64, edge: Edge, ctx: &egui::Context) {
        let Some((window, pane)) = self
            .doc_windows
            .iter()
            .find_map(|window| Some((window.id, window.pane_of(tab)?)))
        else {
            return;
        };
        let id = self.next_doc_id();
        let copy = self
            .doc_windows
            .iter()
            .flat_map(|window| window.root.panes())
            .flat_map(|pane| &pane.tabs)
            .find(|held| held.id == tab)
            .map(|held| Self::copy_document(&held.doc, id, ctx));
        match copy {
            Some(Ok(doc)) => {
                // Its pane stays too, as the tab being split is in it.
                self.trim_document_tabs(Some(tab));
                let spot = Spot::Edge { window, pane, edge };
                self.place_document_tab(Tab { id, doc }, spot, ctx);
            }
            Some(Err(error)) => {
                log::warn!("could not open a document again: {error}");
                self.toast("This document could not open in a window");
            }
            None => {}
        }
    }

    /// Whether moving `tab` to `to` would change anything, and there is
    /// somewhere there to put it.
    pub(crate) fn document_tab_moves(windows: &[DocWindow], tab: u64, to: Spot) -> bool {
        let pane_at = |window: u64, pane: u64| {
            windows
                .iter()
                .find(|held| held.id == window)
                .and_then(|held| {
                    held.root
                        .panes()
                        .into_iter()
                        .find(|candidate| candidate.id == pane)
                })
        };
        match to {
            Spot::Window { .. } => {
                windows.len() < MAX_DOC_WINDOWS
                    && windows
                        .iter()
                        .any(|window| window.holds(tab) && window.count() > 1)
            }
            Spot::Edge { window, pane, .. } => pane_at(window, pane)
                .is_some_and(|pane| pane.position(tab).is_none() || pane.tabs.len() > 1),
            Spot::Tabs { window, pane, .. } => pane_at(window, pane).is_some(),
        }
    }

    fn move_document_tab(&mut self, tab: u64, to: Spot, ctx: &egui::Context) {
        if !Self::document_tab_moves(&self.doc_windows, tab, to) {
            return;
        }
        let Some(held) = self
            .doc_windows
            .iter_mut()
            .find_map(|window| window.root.take(tab))
        else {
            return;
        };
        self.place_document_tab(held, to, ctx);
        // The pane or window it left may be empty now.
        self.doc_windows.retain_mut(DocWindow::settle);
    }

    /// Puts a tab where [`Self::document_tab_moves`] said there is room.
    fn place_document_tab(&mut self, tab: Tab<Doc>, to: Spot, ctx: &egui::Context) {
        let id = tab.id;
        let (pane_id, split_id) = (self.next_doc_id(), self.next_doc_id());
        match to {
            Spot::Window { at } => self.add_window(tab, at),
            Spot::Tabs {
                window,
                pane,
                index,
            } => {
                if let Some(pane) = self
                    .doc_windows
                    .iter_mut()
                    .find(|held| held.id == window)
                    .and_then(|held| held.root.pane_mut(pane))
                {
                    pane.insert(index, tab);
                }
            }
            Spot::Edge { window, pane, edge } => {
                if let Some(held) = self.doc_windows.iter_mut().find(|held| held.id == window) {
                    crate::ui::documents::make_room(ctx, held, pane, edge);
                    if held
                        .root
                        .split(pane, edge, split_id, Pane::new(pane_id, tab))
                        .is_ok()
                    {
                        held.arrived = Some((pane_id, edge));
                    }
                }
            }
        }
        self.show_document_tab(id);
    }

    fn close_document_tab(&mut self, id: u64) {
        let Some(tab) = self
            .doc_windows
            .iter_mut()
            .find_map(|window| window.root.take(id))
        else {
            return;
        };
        self.doc_windows.retain_mut(DocWindow::settle);
        tab.doc.stop();
        if let Doc::Pdf(viewer) = &tab.doc
            && !viewer.pages().is_empty()
        {
            self.pdf_places
                .insert(viewer.path.clone(), (viewer.offset, viewer.zoom));
        }
    }

    /// The chats whose documents are open: on the reader's card or in a
    /// window's tab.
    pub(super) fn document_chats(&self) -> Vec<ChatId> {
        let mut chats: Vec<ChatId> = self
            .doc_windows
            .iter()
            .flat_map(|window| window.root.panes())
            .flat_map(|pane| pane.tabs.iter().map(|tab| tab.doc.chat().to_owned()))
            .collect();
        if let Some(reader) = &self.markdown_viewer {
            chats.push(reader.chat.clone());
        }
        chats
    }

    /// Closes the Markdown reader and every document tab whose chat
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
            .flat_map(|window| window.root.panes())
            .flat_map(|pane| &pane.tabs)
            .filter(|tab| gone(tab.doc.chat()))
            .map(|tab| tab.id)
            .collect();
        for id in closing {
            self.close_document_tab(id);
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
                | Action::OpenDocumentWindow { .. }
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
/// reader. With `wait`, a short Office file is there by the next frame.
fn read(
    path: PathBuf,
    title: String,
    office: Option<crate::office::Kind>,
    chat: ChatId,
    message: String,
    wait: bool,
    ctx: &egui::Context,
) -> std::io::Result<crate::markdown::Reader> {
    match office {
        Some(kind) => {
            crate::markdown::Reader::open_office(path, title, chat, message, kind, wait, ctx)
        }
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

    /// An app with `count` Markdown files on disk, none open.
    fn app(count: usize) -> (App, egui::Context, Vec<PathBuf>, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        let app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let files = (0..count)
            .map(|index| {
                let path = root.path().join(format!("{index}.md"));
                std::fs::write(&path, format!("# File {index}\n")).unwrap();
                path
            })
            .collect();
        (app, egui::Context::default(), files, root)
    }

    fn open(app: &mut App, ctx: &egui::Context, path: &Path, new_window: bool) -> u64 {
        let chat = format!("chat of {}", path.file_name().unwrap().to_string_lossy());
        app.open_document_window(
            path.to_owned(),
            String::new(),
            "",
            chat,
            String::new(),
            new_window,
            true,
            ctx,
        );
        app.document_tab_of(path).expect("an open tab")
    }

    /// The titles in each pane of each window, the one on show marked.
    fn shape(app: &App) -> Vec<Vec<String>> {
        app.doc_windows
            .iter()
            .map(|window| {
                window
                    .root
                    .panes()
                    .iter()
                    .map(|pane| {
                        let titles: Vec<String> = pane
                            .tabs
                            .iter()
                            .map(|tab| {
                                let mark = if tab.id == pane.active { "*" } else { "" };
                                format!("{mark}{}", tab.doc.title().trim_end_matches(".md"))
                            })
                            .collect();
                        titles.join(" ")
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn documents_join_the_window_used_last_as_tabs() {
        let (mut app, ctx, files, _root) = app(5);
        open(&mut app, &ctx, &files[0], false);
        open(&mut app, &ctx, &files[1], false);
        assert_eq!(shape(&app), [["0 *1"]]);
        // Asked for one of its own, it gets a second window, which then
        // takes the next.
        open(&mut app, &ctx, &files[2], true);
        open(&mut app, &ctx, &files[3], false);
        assert_eq!(shape(&app), [["0 *1"], ["2 *3"]]);
        // One that is open is shown where it is, not opened again.
        app.doc_windows
            .iter_mut()
            .for_each(|window| window.focus = false);
        open(&mut app, &ctx, &files[0], false);
        assert_eq!(shape(&app), [["*0 1"], ["2 *3"]]);
        assert!(app.doc_windows[0].focus && !app.doc_windows[1].focus);
        // The next goes beside it.
        open(&mut app, &ctx, &files[4], false);
        assert_eq!(shape(&app), [["0 *4 1"], ["2 *3"]]);
    }

    #[test]
    fn documents_opened_together_share_a_window_with_the_first_on_show() {
        let (mut app, ctx, files, _root) = app(5);
        let picked = |range: std::ops::Range<usize>| -> Vec<ChatDocument> {
            files[range]
                .iter()
                .map(|path| ChatDocument {
                    path: path.clone(),
                    title: String::new(),
                    mime: String::new(),
                    message: String::new(),
                })
                .collect()
        };
        app.open_documents_together("chat", picked(0..3), false, &ctx);
        assert_eq!(shape(&app), [["*0 1 2"]]);
        // In a window of their own, where one open elsewhere joins them.
        app.open_documents_together("chat", picked(2..5), true, &ctx);
        assert_eq!(shape(&app), [["0 *1"], ["*2 3 4"]]);
        app.open_documents_together("chat", picked(0..3), false, &ctx);
        assert_eq!(shape(&app), [["*0 1 2"], ["*3 4"]]);
        assert_eq!(app.doc_window_last, app.doc_windows[0].id);
    }

    #[test]
    fn a_tab_splits_moves_and_leaves_no_empty_pane_or_window() {
        let (mut app, ctx, files, _root) = app(3);
        let tabs: Vec<u64> = files
            .iter()
            .map(|path| open(&mut app, &ctx, path, false))
            .collect();
        let (window, pane) = (app.doc_windows[0].id, app.doc_windows[0].pane);
        app.document_window_command(
            DocCommand::Move {
                tab: tabs[2],
                to: Spot::Edge {
                    window,
                    pane,
                    edge: Edge::Right,
                },
            },
            &ctx,
        );
        assert_eq!(shape(&app), [["0 *1", "*2"]]);
        // Splitting copies the document rather than taking it away.
        app.document_window_command(
            DocCommand::Split {
                tab: tabs[0],
                edge: Edge::Bottom,
            },
            &ctx,
        );
        assert_eq!(shape(&app), [["0 *1", "*0", "*2"]]);
        // Out into a window of its own, and back beside the first.
        app.document_window_command(
            DocCommand::Move {
                tab: tabs[2],
                to: Spot::Window { at: None },
            },
            &ctx,
        );
        assert_eq!(shape(&app), [vec!["0 *1", "*0"], vec!["*2"]]);
        let alone = Spot::Window { at: None };
        assert!(!App::document_tab_moves(&app.doc_windows, tabs[2], alone));
        app.document_window_command(
            DocCommand::Move {
                tab: tabs[2],
                to: Spot::Tabs {
                    window,
                    pane,
                    index: 0,
                },
            },
            &ctx,
        );
        assert_eq!(shape(&app), [["*2 0 1", "*0"]]);
        // Moved within its own row, where the place counts the others.
        app.document_window_command(
            DocCommand::Move {
                tab: tabs[2],
                to: Spot::Tabs {
                    window,
                    pane,
                    index: 1,
                },
            },
            &ctx,
        );
        assert_eq!(shape(&app), [["0 *2 1", "*0"]]);
        app.document_window_command(DocCommand::CloseOthers(tabs[1]), &ctx);
        app.document_window_command(DocCommand::CloseTab(tabs[1]), &ctx);
        assert_eq!(shape(&app), [["*0"]]);
        let left = app.doc_windows[0].focused().unwrap();
        assert_eq!(left.id, app.doc_windows[0].pane);
        app.document_window_command(DocCommand::CloseWindow(window), &ctx);
        assert!(app.doc_windows.is_empty());
    }

    #[test]
    fn a_chat_that_goes_takes_only_its_own_tabs() {
        let (mut app, ctx, files, _root) = app(3);
        open(&mut app, &ctx, &files[0], false);
        open(&mut app, &ctx, &files[1], false);
        open(&mut app, &ctx, &files[2], true);
        assert_eq!(app.document_chats().len(), 3);
        app.close_documents(|chat| chat != "chat of 0.md");
        assert_eq!(shape(&app), [["*0"]]);
    }

    #[test]
    fn tabs_and_windows_have_a_limit() {
        let (mut app, ctx, files, _root) = app(MAX_DOC_TABS + 1);
        for path in &files[..MAX_DOC_WINDOWS + 1] {
            open(&mut app, &ctx, path, true);
        }
        assert_eq!(app.doc_windows.len(), MAX_DOC_WINDOWS);
        for path in &files[MAX_DOC_WINDOWS + 1..] {
            open(&mut app, &ctx, path, false);
        }
        let count: usize = app.doc_windows.iter().map(DocWindow::count).sum();
        assert_eq!(count, MAX_DOC_TABS);
        // The oldest tab behind another went; the first is still on show.
        assert!(app.document_tab_of(&files[0]).is_some());
        assert!(app.document_tab_of(&files[MAX_DOC_WINDOWS - 1]).is_none());
    }

    #[test]
    fn splitting_the_oldest_tab_at_the_limit_keeps_it() {
        let (mut app, ctx, files, _root) = app(MAX_DOC_TABS);
        let tabs: Vec<u64> = files
            .iter()
            .map(|path| open(&mut app, &ctx, path, false))
            .collect();
        app.document_window_command(
            DocCommand::Split {
                tab: tabs[0],
                edge: Edge::Right,
            },
            &ctx,
        );
        let window = &app.doc_windows[0];
        assert_eq!(window.count(), MAX_DOC_TABS);
        assert!(window.holds(tabs[0]));
        assert_eq!(window.root.panes().len(), 2);
        assert_eq!(window.focused().unwrap().tabs[0].doc.path(), files[0]);
        // The next oldest made the room.
        assert!(!window.holds(tabs[1]));
    }
}
