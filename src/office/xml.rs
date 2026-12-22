//! Small helpers over quick-xml for the Office parts.

use std::io::BufRead;

use quick_xml::events::{BytesRef, BytesStart, BytesText};
use quick_xml::{Reader, XmlVersion};

/// A streaming reader with the settings every part uses: no trimming (a
/// space between two runs is text), no end-name checks (a mismatched tag in
/// a damaged file reads on instead of failing the whole document).
pub fn reader<R: BufRead>(source: R) -> Reader<R> {
    let mut reader = Reader::from_reader(source);
    let config = reader.config_mut();
    config.trim_text(false);
    config.check_end_names = false;
    config.expand_empty_elements = false;
    reader
}

/// The value of the attribute whose local name is `name`, unescaped.
pub fn attr(element: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| attribute.key.local_name().as_ref() == name)
        .map(
            |attribute| match attribute.normalized_value(XmlVersion::Implicit1_0) {
                Ok(value) => value.into_owned(),
                Err(_) => String::from_utf8_lossy(&attribute.value).into_owned(),
            },
        )
}

/// The value of a relationship attribute such as `r:id` or `r:embed`: one
/// with a namespace prefix, so a plain `id` beside it (as on a slide's
/// `<p:sldId id="256" r:id="rId2"/>`) is not taken for it.
pub fn relation(element: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| {
            attribute.key.prefix().is_some() && attribute.key.local_name().as_ref() == name
        })
        .map(|attribute| String::from_utf8_lossy(&attribute.value).into_owned())
}

/// Whether an on/off property such as `<w:b/>` or `<w:b w:val="0"/>` is on.
pub fn on(element: &BytesStart<'_>) -> bool {
    !matches!(
        attr(element, b"val").as_deref(),
        Some("0" | "false" | "off" | "none")
    )
}

/// A text event as a string. Entities arrive apart, as [`reference`]s.
pub fn text(text: &BytesText<'_>) -> String {
    match text.decode() {
        Ok(decoded) => decoded.into_owned(),
        Err(_) => String::from_utf8_lossy(text).into_owned(),
    }
}

/// An entity reference (`&amp;`, `&#160;`) as the text it stands for.
pub fn reference(reference: &BytesRef<'_>) -> Option<String> {
    if let Ok(Some(character)) = reference.resolve_char_ref() {
        return Some(character.to_string());
    }
    let name = reference.decode().ok()?;
    quick_xml::escape::resolve_predefined_entity(&name).map(str::to_owned)
}
