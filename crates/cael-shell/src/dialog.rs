use cael_core::i18n::Localizer;
use cael_core::util::strip_bidi_controls;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppDialogButton {
    pub id: String,
    pub label: String,
    pub variant: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppDialogSpec {
    pub id: u64,
    pub level: &'static str,
    pub title: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub buttons: Vec<AppDialogButton>,
    pub cancel_id: String,
    pub default_focus_id: String,
}

impl AppDialogSpec {
    fn notice_with_ok_label(
        level: &'static str,
        title: impl Into<String>,
        message: impl Into<String>,
        detail: Option<String>,
        ok_label: &str,
    ) -> Self {
        Self {
            id: 0,
            level,
            title: strip_bidi_controls(&title.into()),
            message: strip_bidi_controls(&message.into()),
            detail: detail.map(|d| strip_bidi_controls(&d)),
            buttons: vec![AppDialogButton {
                id: "ok".to_string(),
                label: strip_bidi_controls(ok_label),
                variant: "primary",
            }],
            cancel_id: "ok".to_string(),
            default_focus_id: "ok".to_string(),
        }
    }

    pub fn notice(
        level: &'static str,
        title: impl Into<String>,
        message: impl Into<String>,
        detail: Option<String>,
    ) -> Self {
        Self::notice_with_ok_label(level, title, message, detail, "OK")
    }

    pub fn notice_i18n(
        i18n: &Localizer,
        level: &'static str,
        title: impl Into<String>,
        message: impl Into<String>,
        detail: Option<String>,
    ) -> Self {
        Self::notice_with_ok_label(level, title, message, detail, i18n.t("common.dialog.ok"))
    }

    #[allow(clippy::too_many_arguments)]
    fn confirm_with_cancel_label(
        id: u64,
        level: &'static str,
        title: impl Into<String>,
        message: impl Into<String>,
        detail: Option<String>,
        confirm_id: impl Into<String>,
        confirm_label: impl Into<String>,
        confirm_variant: &'static str,
        cancel_label: &str,
    ) -> Self {
        let confirm_id = confirm_id.into();
        let default_focus_id = if confirm_variant == "danger" {
            "cancel".to_string()
        } else {
            confirm_id.clone()
        };
        Self {
            id,
            level,
            title: strip_bidi_controls(&title.into()),
            message: strip_bidi_controls(&message.into()),
            detail: detail.map(|d| strip_bidi_controls(&d)),
            buttons: vec![
                AppDialogButton {
                    id: confirm_id,
                    label: strip_bidi_controls(&confirm_label.into()),
                    variant: confirm_variant,
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: strip_bidi_controls(cancel_label),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn confirm(
        id: u64,
        level: &'static str,
        title: impl Into<String>,
        message: impl Into<String>,
        detail: Option<String>,
        confirm_id: impl Into<String>,
        confirm_label: impl Into<String>,
        confirm_variant: &'static str,
    ) -> Self {
        Self::confirm_with_cancel_label(
            id,
            level,
            title,
            message,
            detail,
            confirm_id,
            confirm_label,
            confirm_variant,
            "Cancel",
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn confirm_i18n(
        i18n: &Localizer,
        id: u64,
        level: &'static str,
        title: impl Into<String>,
        message: impl Into<String>,
        detail: Option<String>,
        confirm_id: impl Into<String>,
        confirm_label: impl Into<String>,
        confirm_variant: &'static str,
    ) -> Self {
        Self::confirm_with_cancel_label(
            id,
            level,
            title,
            message,
            detail,
            confirm_id,
            confirm_label,
            confirm_variant,
            i18n.t("common.dialog.cancel"),
        )
    }

    fn unsaved_changes_with_strings(
        id: u64,
        title_label: &str,
        message: String,
        save_label: &str,
        dont_save_label: &str,
        cancel_label: &str,
    ) -> Self {
        Self {
            id,
            level: "warning",
            title: strip_bidi_controls(title_label),
            message: strip_bidi_controls(&message),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "save".to_string(),
                    label: strip_bidi_controls(save_label),
                    variant: "primary",
                },
                AppDialogButton {
                    id: "discard".to_string(),
                    label: strip_bidi_controls(dont_save_label),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: strip_bidi_controls(cancel_label),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "save".to_string(),
        }
    }

    pub fn unsaved_changes(id: u64, title: &str, closing: bool) -> Self {
        let safe_title = strip_bidi_controls(title);
        let action_verb = if closing { "closing" } else { "continuing" };
        Self::unsaved_changes_with_strings(
            id,
            "Unsaved Changes",
            format!("Save changes to \"{safe_title}\" before {action_verb}?"),
            "Save",
            "Don't Save",
            "Cancel",
        )
    }

    pub fn unsaved_changes_i18n(i18n: &Localizer, id: u64, title: &str, closing: bool) -> Self {
        let safe_title = strip_bidi_controls(title);
        let msg_key = if closing {
            "common.dialog.unsaved_message_closing"
        } else {
            "common.dialog.unsaved_message_continuing"
        };
        Self::unsaved_changes_with_strings(
            id,
            i18n.t("common.dialog.unsaved_title"),
            i18n.t_fmt(msg_key, &[("title", safe_title.as_str())]),
            i18n.t("common.dialog.save"),
            i18n.t("common.dialog.dont_save"),
            i18n.t("common.dialog.cancel"),
        )
    }

    fn confirm_external_link_with_strings(
        id: u64,
        url: &str,
        title_label: &str,
        message_label: &str,
        open_label: &str,
        copy_label: &str,
        cancel_label: &str,
    ) -> Self {
        Self {
            id,
            level: "info",
            title: strip_bidi_controls(title_label),
            message: strip_bidi_controls(message_label),
            detail: Some(strip_bidi_controls(url)),
            buttons: vec![
                AppDialogButton {
                    id: "open".to_string(),
                    label: strip_bidi_controls(open_label),
                    variant: "primary",
                },
                AppDialogButton {
                    id: "copy".to_string(),
                    label: strip_bidi_controls(copy_label),
                    variant: "default",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: strip_bidi_controls(cancel_label),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "open".to_string(),
        }
    }

    pub fn confirm_external_link(id: u64, url: &str) -> Self {
        Self::confirm_external_link_with_strings(
            id,
            url,
            "Open External Link",
            "Open this external link in your default application?",
            "Open in Browser",
            "Copy Link",
            "Cancel",
        )
    }

    pub fn confirm_external_link_i18n(i18n: &Localizer, id: u64, url: &str) -> Self {
        Self::confirm_external_link_with_strings(
            id,
            url,
            i18n.t("common.dialog.external_link_title"),
            i18n.t("common.dialog.external_link_message"),
            i18n.t("common.dialog.external_link_open"),
            i18n.t("common.dialog.external_link_copy"),
            i18n.t("common.dialog.cancel"),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingDialogEntry<K> {
    id: u64,
    nav_version: u64,
    tab_id: u64,
    kind: K,
}

#[derive(Debug, Clone)]
pub struct PendingDialogGuard<K> {
    next_id: u64,
    entry: Option<PendingDialogEntry<K>>,
}

impl<K> Default for PendingDialogGuard<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K> PendingDialogGuard<K> {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            entry: None,
        }
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    pub fn set(&mut self, id: u64, nav_version: u64, tab_id: u64, kind: K) {
        self.entry = Some(PendingDialogEntry {
            id,
            nav_version,
            tab_id,
            kind,
        });
    }

    pub fn clear(&mut self) {
        self.entry = None;
    }

    pub fn is_active(&self) -> bool {
        self.entry.is_some()
    }

    /// Resolves a dialog response against the currently active pending dialog.
    ///
    /// - If `id == 0` or `entry.id != id`, returns `None` **without** clearing the active dialog
    ///   so unrelated or out-of-order responses cannot dismiss it.
    /// - If `entry.id == id`, clears the active dialog and returns `Some(kind)` only if
    ///   `nav_version` matches and either `tab_id` matches or `allow_cross_tab(&kind)` is true.
    pub fn take_matching(
        &mut self,
        id: u64,
        cur_nav_version: u64,
        cur_tab_id: u64,
        allow_cross_tab: impl FnOnce(&K) -> bool,
    ) -> Option<K> {
        if id == 0 {
            return None;
        }
        if !self.entry.as_ref().is_some_and(|e| e.id == id) {
            return None;
        }
        let entry = self.entry.take()?;
        if entry.nav_version != cur_nav_version
            || (!allow_cross_tab(&entry.kind) && entry.tab_id != cur_tab_id)
        {
            return None;
        }
        Some(entry.kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dialog_specs_strip_bidi_controls() {
        let notice = AppDialogSpec::notice(
            "warning",
            "Bad\u{202E}Title",
            "Message\u{2066}Body\u{2069}",
            Some("C:\\temp\\\u{202E}cod.exe".to_string()),
        );
        assert_eq!(notice.id, 0);
        assert_eq!(notice.title, "BadTitle");
        assert_eq!(notice.message, "MessageBody");
        assert_eq!(notice.detail.as_deref(), Some("C:\\temp\\cod.exe"));

        let link = AppDialogSpec::confirm_external_link(5, "https://example.com/\u{202E}exe");
        assert_eq!(link.id, 5);
        assert_eq!(link.detail.as_deref(), Some("https://example.com/exe"));
        assert_eq!(link.buttons.len(), 3);
        assert_eq!(link.buttons[0].id, "open");
        assert_eq!(link.buttons[0].label, "Open in Browser");
        assert_eq!(link.buttons[0].variant, "primary");
        assert_eq!(link.buttons[1].id, "copy");
        assert_eq!(link.buttons[1].label, "Copy Link");
        assert_eq!(link.buttons[1].variant, "default");
        assert_eq!(link.buttons[2].id, "cancel");
        assert_eq!(link.default_focus_id, "open");

        let unsaved = AppDialogSpec::unsaved_changes(7, "doc\u{202E}.md", true);
        assert!(unsaved.message.contains("doc.md"));
        assert!(unsaved.message.contains("closing"));
        assert_eq!(unsaved.default_focus_id, "save");

        let danger = AppDialogSpec::confirm(
            8,
            "warning",
            "Overwrite\u{200F}",
            "Proceed?",
            None,
            "overwrite",
            "Overwrite\u{202D}",
            "danger",
        );
        assert_eq!(danger.title, "Overwrite");
        assert_eq!(danger.buttons[0].label, "Overwrite");
        assert_eq!(danger.default_focus_id, "cancel");
    }

    #[test]
    fn test_pending_dialog_guard_id_mismatch_and_staleness() {
        #[derive(Debug, PartialEq, Eq)]
        enum Kind {
            ExternalLink,
            CloseWindow,
        }

        let mut guard = PendingDialogGuard::new();
        let id1 = guard.alloc_id();
        assert_eq!(id1, 1);
        let id2 = guard.alloc_id();
        assert_eq!(id2, 2);

        guard.set(id2, 10, 3, Kind::ExternalLink);

        // id == 0 or mismatched id MUST return None WITHOUT clearing the active dialog.
        assert_eq!(guard.take_matching(0, 10, 3, |_| false), None);
        assert!(guard.is_active());
        assert_eq!(guard.take_matching(id1, 10, 3, |_| false), None);
        assert!(guard.is_active());

        // Matching id with stale nav_version clears the entry and returns None.
        assert_eq!(guard.take_matching(id2, 11, 3, |_| true), None);
        assert!(!guard.is_active());

        // Matching id with stale tab_id clears and returns None unless allow_cross_tab is true.
        let id3 = guard.alloc_id();
        guard.set(id3, 12, 3, Kind::ExternalLink);
        assert_eq!(guard.take_matching(id3, 12, 4, |_| false), None);
        assert!(!guard.is_active());

        let id4 = guard.alloc_id();
        guard.set(id4, 12, 3, Kind::CloseWindow);
        assert_eq!(
            guard.take_matching(id4, 12, 4, |k| matches!(k, Kind::CloseWindow)),
            Some(Kind::CloseWindow)
        );
        assert!(!guard.is_active());
    }

    #[test]
    fn test_dialog_specs_i18n_en_ar_uk() {
        use cael_core::i18n::{build_localizer, BUILTIN_COMMON_LOCALES};
        use std::collections::BTreeMap;

        let empty = BTreeMap::new();
        let (en, _) = build_localizer(
            "en-US",
            "en-US",
            &[],
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        let (ar, _) = build_localizer("ar", "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);
        let (uk, _) = build_localizer("uk", "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);

        for (code, loc) in [("en-US", &en), ("ar", &ar), ("uk", &uk)] {
            let notice = AppDialogSpec::notice_i18n(
                loc,
                "warning",
                "Bad\u{202E}Title",
                "Msg\u{202E}Body",
                Some("C:\\temp\\\u{202E}cod.exe".to_string()),
            );
            assert_eq!(notice.id, 0, "{code}");
            assert_eq!(notice.title, "BadTitle", "{code}");
            assert_eq!(notice.message, "MsgBody", "{code}");
            assert_eq!(
                notice.detail.as_deref(),
                Some("C:\\temp\\cod.exe"),
                "{code}"
            );
            assert_eq!(notice.buttons[0].id, "ok", "{code}");
            assert_eq!(notice.buttons[0].label, loc.t("common.dialog.ok"), "{code}");
            if code != "en-US" {
                assert_ne!(notice.buttons[0].label, "OK", "{code}");
            }

            let danger = AppDialogSpec::confirm_i18n(
                loc,
                8,
                "warning",
                "Overwrite\u{200F}",
                "Proceed?\u{202E}",
                None,
                "overwrite",
                "Overwrite\u{202D}",
                "danger",
            );
            assert_eq!(danger.id, 8, "{code}");
            assert_eq!(danger.title, "Overwrite", "{code}");
            assert_eq!(danger.message, "Proceed?", "{code}");
            assert_eq!(danger.buttons[0].label, "Overwrite", "{code}");
            assert_eq!(
                danger.buttons[1].label,
                loc.t("common.dialog.cancel"),
                "{code}"
            );
            assert_eq!(danger.default_focus_id, "cancel", "{code}");
            if code != "en-US" {
                assert_ne!(danger.buttons[1].label, "Cancel", "{code}");
            }

            let unsaved_close = AppDialogSpec::unsaved_changes_i18n(loc, 7, "doc\u{202E}.md", true);
            assert_eq!(unsaved_close.id, 7, "{code}");
            assert_eq!(
                unsaved_close.title,
                loc.t("common.dialog.unsaved_title"),
                "{code}"
            );
            assert!(unsaved_close.message.contains("doc.md"), "{code}");
            assert!(!unsaved_close.message.contains('\u{202E}'), "{code}");
            assert_eq!(
                unsaved_close.message,
                loc.t_fmt(
                    "common.dialog.unsaved_message_closing",
                    &[("title", "doc.md")]
                ),
                "{code}"
            );
            assert_eq!(
                unsaved_close.buttons[0].label,
                loc.t("common.dialog.save"),
                "{code}"
            );
            assert_eq!(
                unsaved_close.buttons[1].label,
                loc.t("common.dialog.dont_save"),
                "{code}"
            );
            assert_eq!(
                unsaved_close.buttons[2].label,
                loc.t("common.dialog.cancel"),
                "{code}"
            );
            assert_eq!(unsaved_close.default_focus_id, "save", "{code}");
            if code != "en-US" {
                assert_ne!(unsaved_close.title, "Unsaved Changes", "{code}");
                assert_ne!(unsaved_close.buttons[0].label, "Save", "{code}");
                assert_ne!(unsaved_close.buttons[1].label, "Don't Save", "{code}");
            }

            let unsaved_cont =
                AppDialogSpec::unsaved_changes_i18n(loc, 9, "notes\u{202E}.txt", false);
            assert_eq!(
                unsaved_cont.message,
                loc.t_fmt(
                    "common.dialog.unsaved_message_continuing",
                    &[("title", "notes.txt")]
                ),
                "{code}"
            );

            let link = AppDialogSpec::confirm_external_link_i18n(
                loc,
                5,
                "https://example.com/\u{202E}exe",
            );
            assert_eq!(link.id, 5, "{code}");
            assert_eq!(
                link.title,
                loc.t("common.dialog.external_link_title"),
                "{code}"
            );
            assert_eq!(
                link.message,
                loc.t("common.dialog.external_link_message"),
                "{code}"
            );
            assert_eq!(
                link.detail.as_deref(),
                Some("https://example.com/exe"),
                "{code}"
            );
            assert_eq!(link.buttons.len(), 3, "{code}");
            assert_eq!(
                link.buttons[0].label,
                loc.t("common.dialog.external_link_open"),
                "{code}"
            );
            assert_eq!(link.buttons[1].id, "copy", "{code}");
            assert_eq!(
                link.buttons[1].label,
                loc.t("common.dialog.external_link_copy"),
                "{code}"
            );
            assert_eq!(
                link.buttons[2].label,
                loc.t("common.dialog.cancel"),
                "{code}"
            );
            assert_eq!(link.default_focus_id, "open", "{code}");
            if code != "en-US" {
                assert_ne!(link.title, "Open External Link", "{code}");
                assert_ne!(link.buttons[0].label, "Open in Browser", "{code}");
                assert_ne!(link.buttons[1].label, "Copy Link", "{code}");
            }
        }
    }
}
