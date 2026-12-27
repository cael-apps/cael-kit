use std::borrow::Cow;

use cael_core::fonts::{is_valid_user_font_id, UserFontStore, USER_FONT_ROUTE_PREFIX};
use wry::http::{header, Response};

/// Resolved static or opaque user-font asset ready for custom-protocol delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAsset {
    pub bytes: Cow<'static, [u8]>,
    pub mime: &'static str,
}

/// Resolves `/cael/*` embedded UI assets (including bundled Atkinson fonts and `OFL.txt`) and
/// `/cael/user-fonts/<id>` drop-in font assets via opaque allowlisted IDs.
pub fn resolve_cael_asset(path: &str, user_fonts: Option<&UserFontStore>) -> Option<ResolvedAsset> {
    let clean = path.split('?').next().unwrap_or(path);
    if let Some(id) = clean.strip_prefix(USER_FONT_ROUTE_PREFIX) {
        if !is_valid_user_font_id(id) {
            return None;
        }
        let (arc, mime) = user_fonts?.get_asset(id)?;
        return Some(ResolvedAsset {
            bytes: Cow::Owned(arc.to_vec()),
            mime,
        });
    }
    let asset = cael_ui::get_asset(clean)?;
    Some(ResolvedAsset {
        bytes: Cow::Borrowed(asset.bytes),
        mime: asset.mime,
    })
}

/// Builds a custom-protocol HTTP response with hardened `X-Content-Type-Options: nosniff` and
/// `Cache-Control: no-store` headers.
pub fn build_asset_response(
    status: u16,
    mime: &str,
    body: Cow<'static, [u8]>,
) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .expect("static HTTP response headers are valid")
}
