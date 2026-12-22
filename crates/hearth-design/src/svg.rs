//! What the vendored drawings (`crate::icons`, `crate::glyphs`) need of SVG.

/// The value of the first attribute called `name` in an SVG document.
pub(crate) fn attribute<'a>(svg: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!(" {name}=\"");
    let start = svg.find(&marker)? + marker.len();
    let end = start + svg[start..].find('"')?;
    Some(&svg[start..end])
}
