//! What the vendored drawings (`crate::icons`, `crate::glyphs`,
//! `crate::logo`) need of SVG.

/// The value of the first attribute called `name` in an SVG document.
pub(crate) fn attribute<'a>(svg: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!(" {name}=\"");
    let start = svg.find(&marker)? + marker.len();
    let end = start + svg[start..].find('"')?;
    Some(&svg[start..end])
}

/// The opening tag of the element whose `id` is `id` in an SVG document.
pub(crate) fn element<'a>(svg: &'a str, id: &str) -> Option<&'a str> {
    let marker = format!(" id=\"{id}\"");
    let start = svg[..svg.find(&marker)?].rfind('<')?;
    let end = start + svg[start..].find('>')?;
    Some(&svg[start..end])
}
