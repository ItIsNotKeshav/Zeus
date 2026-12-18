//! Documents popped out into windows of their own (`app::documents`): each
//! a PDF or a Markdown file, drawn by its viewer as on the card, in an
//! ordinary window that can be moved, resized and kept beside the chats.
//! Like the chat pop-out, each window is an immediate viewport drawn with the
//! main window's frame.

use egui::{Key, Modifiers, vec2};

use crate::app::App;
use crate::app::documents::{Doc, pdf_command};
use crate::model::Action;

/// A window's first size, and the least it shrinks to.
const PDF_SIZE: egui::Vec2 = vec2(820.0, 980.0);
const MARKDOWN_SIZE: egui::Vec2 = vec2(860.0, 920.0);
const MIN_SIZE: egui::Vec2 = vec2(380.0, 420.0);

pub fn show(app: &mut App, ctx: &egui::Context) {
    if app.doc_windows.is_empty() {
        return;
    }
    let palette = app.palette;
    let locale = app.locale;
    let now = ctx.input(|input| input.time);
    let mut windows = std::mem::take(&mut app.doc_windows);
    let mut out = Vec::new();
    let mut toasts = Vec::new();
    for window in &mut windows {
        let id = egui::ViewportId::from_hash_of(("zeus-document", window.id));
        let size = match window.doc {
            Doc::Pdf(_) => PDF_SIZE,
            Doc::Markdown(_) => MARKDOWN_SIZE,
        };
        let builder = egui::ViewportBuilder::default()
            .with_title(window.doc.title())
            .with_inner_size(size)
            .with_min_inner_size(MIN_SIZE);
        let focus = std::mem::take(&mut window.focus);
        let number = window.id;
        ctx.show_viewport_immediate(id, builder, |ui, class| {
            let ctx = ui.ctx().clone();
            if class == egui::ViewportClass::Immediate
                && ctx.input(|input| input.viewport().close_requested())
            {
                out.push(Action::CloseDocumentWindow(number));
                return;
            }
            if focus {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            let mut actions = Vec::new();
            keys(&ctx, &window.doc, &mut actions);
            match &mut window.doc {
                Doc::Pdf(viewer) => {
                    super::pdf::window(ui, viewer, &palette, locale, now, &mut actions);
                }
                Doc::Markdown(reader) => {
                    if std::mem::take(&mut reader.fresh) {
                        reader.glide = None;
                    }
                    super::markdown::window(ui, reader, &palette, locale, now, &mut actions);
                }
            }
            // The window's own commands apply to its own viewer; the rest
            // leave for the app when they name their own target.
            for action in actions {
                match (&action, &mut window.doc) {
                    (Action::ClosePdf | Action::CloseMarkdown, _) => {
                        out.push(Action::CloseDocumentWindow(number));
                    }
                    (
                        Action::FindInPdf
                        | Action::ClosePdfSearch
                        | Action::CopyPdfText
                        | Action::SelectAllPdfText
                        | Action::ZoomPdf(_),
                        Doc::Pdf(viewer),
                    ) => toasts.push(pdf_command(viewer, &action, &ctx)),
                    (Action::ToggleMarkdownSource, Doc::Markdown(reader)) => {
                        if reader.office.is_none() {
                            reader.show_source = !reader.show_source;
                        }
                    }
                    (Action::ZoomMarkdown(factor), Doc::Markdown(reader)) => {
                        reader.zoom_by(*factor);
                    }
                    (Action::FindInMarkdown, Doc::Markdown(reader)) => reader.find(&ctx),
                    (Action::CloseMarkdownSearch, Doc::Markdown(reader)) => reader.close_search(),
                    _ if App::document_window_allows(&action) => out.push(action),
                    _ => {}
                }
            }
        });
    }
    // Nothing adds a window while they are drawn: actions apply afterwards.
    windows.append(&mut app.doc_windows);
    app.doc_windows = windows;
    app.actions.extend(out);
    for toast in toasts {
        app.pdf_toast(toast);
    }
}

/// A document window's keys: Ctrl+W closes it, and +, - and 0 zoom, with
/// Ctrl or alone while nothing typed takes them, as in the media viewer; in a
/// PDF, Escape closes the search, Ctrl+F searches and Ctrl+A and Ctrl+C
/// select and copy the text; in Markdown (and a Word, Excel or PowerPoint
/// file), Escape closes the search, Ctrl+F searches and Ctrl+U shows the
/// source.
fn keys(ctx: &egui::Context, doc: &Doc, actions: &mut Vec<Action>) {
    let typing = ctx.text_edit_focused();
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::COMMAND, Key::W) {
            actions.push(Action::ClosePdf);
        }
        match doc {
            Doc::Pdf(viewer) => {
                if viewer.search.open && input.consume_key(Modifiers::NONE, Key::Escape) {
                    actions.push(Action::ClosePdfSearch);
                }
                if input.consume_key(Modifiers::COMMAND, Key::F) {
                    actions.push(Action::FindInPdf);
                }
                if !typing {
                    if viewer.selection().is_some()
                        && input
                            .events
                            .iter()
                            .any(|event| matches!(event, egui::Event::Copy))
                    {
                        actions.push(Action::CopyPdfText);
                    }
                    if input.consume_key(Modifiers::COMMAND, Key::A) {
                        actions.push(Action::SelectAllPdfText);
                    }
                }
                actions.extend(
                    super::viewer_bar::zoom_keys(input, typing)
                        .into_iter()
                        .map(super::viewer_bar::pdf_zoom),
                );
            }
            Doc::Markdown(reader) => {
                if reader.search.open && input.consume_key(Modifiers::NONE, Key::Escape) {
                    actions.push(Action::CloseMarkdownSearch);
                }
                if input.consume_key(Modifiers::COMMAND, Key::F) {
                    actions.push(Action::FindInMarkdown);
                }
                if input.consume_key(Modifiers::COMMAND, Key::U) {
                    actions.push(Action::ToggleMarkdownSource);
                }
                actions.extend(
                    super::viewer_bar::zoom_keys(input, typing)
                        .into_iter()
                        .map(super::viewer_bar::markdown_zoom),
                );
            }
        }
    });
}
