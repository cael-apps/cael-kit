#!/usr/bin/env python3
"""Tier 1 Playwright UI conformance suite for cael-kit (crates/cael-ui/assets/*)."""

from __future__ import annotations

import json
import re
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts" / "ci"))

import cael_ui_conformance as conf  # noqa: E402


def parse_theme_display_name(tid: str, css: str) -> str:
    for line in css.splitlines()[:5]:
        m = re.match(r"^\s*/\*\s*@name:\s*(.*?)\s*\*/\s*$", line)
        if m and m.group(1):
            return m.group(1)
    return " ".join(part.capitalize() for part in re.split(r"[-_]", tid) if part)


def load_themes(themes_dir: Path) -> list[dict]:
    items = []
    for path in sorted(themes_dir.glob("*.css"), key=lambda p: p.stem):
        css = path.read_text(encoding="utf-8")
        tid = path.stem.lower()
        items.append({"id": tid, "name": parse_theme_display_name(tid, css), "is_user": False, "css": css})
    items.sort(key=lambda t: (0 if t["id"] == "default" else 1, t["id"]))
    return items


def main() -> int:
    locales_dir = ROOT / "crates" / "cael-core" / "locales"
    themes_dir = ROOT / "crates" / "cael-core" / "themes"
    assets_dir = ROOT / "crates" / "cael-ui" / "assets"
    fixture_dir = ROOT / "ui-test"

    meta_list, raw_strings = conf.load_locales_from_dir(locales_dir)
    themes = load_themes(themes_dir)
    atkinson_woff2 = (assets_dir / "fonts" / "AtkinsonHyperlegibleNext-Variable.woff2").read_bytes()

    with tempfile.TemporaryDirectory(prefix="cael-kit-ui-") as td:
        site = Path(td)
        shutil.copytree(assets_dir, site / "cael")
        shutil.copy(fixture_dir / "fixture.html", site / "index.html")
        shutil.copy(fixture_dir / "fixture.js", site / "fixture.js")

        def user_font_route(handler, parsed):
            fid = parsed.path.removeprefix("/cael/user-fonts/")
            if fid == "valid-dropin":
                handler._send_bytes(200, atkinson_woff2, "font/woff2")
                return True
            if fid == "broken-dropin":
                handler._send_bytes(404, b"Not Found", "text/plain; charset=utf-8")
                return True
            return False

        init_data = (
            "window.__MOCK_LOCALES_META = " + json.dumps(meta_list, ensure_ascii=False) + ";\n"
            + "window.__MOCK_LOCALES_RAW = " + json.dumps(raw_strings, ensure_ascii=False) + ";\n"
            + "window.__MOCK_THEMES = " + json.dumps(themes, ensure_ascii=False) + ";\n"
        )

        with conf.LocalAssetServer(site, extra_routes={"/cael/user-fonts/": user_font_route}) as srv:
            with conf.UiConformanceSession("cael-kit", srv.base_url, init_scripts=[init_data]) as sess:
                page = sess.page
                page.goto(f"{srv.base_url}/")
                sess.wait_js(page, "() => Boolean(window.CaelUI && window.CaelI18n && window.__FIXTURE)")

                sess.step("boot under strict CSP and verify Atkinson fonts")
                conf.assert_atkinson_fonts_loaded(
                    page,
                    ui_selector="#toolbar",
                    mono_selector="#code-sample",
                    expect_mono=True,
                )
                content_font = page.evaluate("() => getComputedStyle(document.querySelector('#content-pane')).fontFamily")
                assert "Atkinson Hyperlegible Next" in content_font, content_font
                conf.assert_no_raw_i18n_leaks(page)

                sess.step("standard toolbar slots, icon-only enforcement, and stable theme button")
                conf.assert_standard_toolbar(
                    page,
                    expect_standard_actions=True,
                    expect_secondary_ids=["btn-up"],
                    expect_zoom=True,
                    expect_save_absent=True,
                )

                sess.step("toolbar menu popover navigation and roving-tabindex tabs")
                page.click("#btn-menu-file")
                assert page.locator("#popover-root .cael-menu-popover").is_visible()
                page.keyboard.press("ArrowRight")
                assert page.locator("#mi-edit-noop").is_visible()
                page.keyboard.press("Escape")
                assert page.locator("#popover-root .cael-menu-popover").count() == 0
                assert page.evaluate("() => document.activeElement && document.activeElement.id === 'btn-menu-edit'")
                page.locator('.tab-item[data-tab-id="tab-1"]').focus()
                page.keyboard.press("ArrowRight")
                assert page.evaluate("() => document.activeElement && document.activeElement.dataset.tabId === 'tab-2'")

                sess.step("preferences modal: alphabetical Intl.Collator sort, globe icon, focus trap")
                page.locator("#btn-menu-commands").focus()
                page.keyboard.press("Control+,")
                sess.wait_js(page, "() => !document.getElementById('prefs-modal').classList.contains('hidden')")
                conf.assert_prefs_categories_sorted(page)
                page.click('[data-prefs-tab="language"]')
                sess.wait_js(page, "() => Boolean(document.getElementById('pref-language-select'))")
                conf.assert_66_locale_selector(page)
                conf.assert_modal_a11y_and_focus_trap(
                    page,
                    "#prefs-modal",
                    "#main-content",
                    trigger_selector="#btn-menu-commands",
                    expected_role="dialog",
                    press_escape_to_close=True,
                )

                sess.step("preferences live language switching preserves focus and uncommitted edits")
                page.keyboard.press("Control+,")
                sess.wait_js(page, "() => !document.getElementById('prefs-modal').classList.contains('hidden')")
                page.click('[data-prefs-tab="behavior"]')
                page.check("#pref-uncommitted-flag")
                page.click('[data-prefs-tab="language"]')
                page.locator("#pref-language-select").focus()
                page.select_option("#pref-language-select", "ar")
                sess.wait_js(page, "() => document.documentElement.lang === 'ar' && document.documentElement.dir === 'rtl'")
                assert page.evaluate("() => document.activeElement && document.activeElement.id === 'pref-language-select'")
                conf.assert_prefs_categories_sorted(page)
                conf.assert_66_locale_selector(page)
                conf.assert_rtl_chrome_and_ltr_isolates(page, ltr_selectors=["#tech-pane"], expected_lang="ar")
                arrow_transform = page.evaluate("() => getComputedStyle(document.querySelector('#dir-arrow-sample svg')).transform")
                assert arrow_transform != "none", f"expected mirrored directional icon in RTL, got {arrow_transform}"
                page.select_option("#pref-language-select", "fa")
                sess.wait_js(page, "() => document.documentElement.lang === 'fa' && document.documentElement.dir === 'rtl'")
                conf.assert_prefs_categories_sorted(page)
                conf.assert_66_locale_selector(page)
                conf.assert_rtl_chrome_and_ltr_isolates(page, ltr_selectors=["#tech-pane"], expected_lang="fa")
                page.select_option("#pref-language-select", "ur")
                sess.wait_js(page, "() => document.documentElement.lang === 'ur' && document.documentElement.dir === 'rtl'")
                conf.assert_prefs_categories_sorted(page)
                conf.assert_66_locale_selector(page)
                conf.assert_rtl_chrome_and_ltr_isolates(page, ltr_selectors=["#tech-pane"], expected_lang="ur")
                page.click('[data-prefs-tab="behavior"]')
                assert page.is_checked("#pref-uncommitted-flag"), "uncommitted edit lost on live language switch"
                page.click('[data-prefs-tab="language"]')

                sess.step("CLDR plurals (6/4/3/1-form) across common.status.items and common.palette.result_count")
                switch_fn = lambda code: page.evaluate("(c) => window.__FIXTURE.switchLocale(c)", code)
                conf.assert_cldr_plurals(page, "common.status.items", switch_fn)
                conf.assert_cldr_plurals(page, "common.palette.result_count", switch_fn)

                sess.step("category sort in fr-FR, de-DE, ja and sparse delta checks (en-GB/CA/AU, es-419, fr-CA, de-CH, pt-PT)")
                for loc in ("fr-FR", "de-DE", "ja"):
                    switch_fn(loc)
                    conf.assert_prefs_categories_sorted(page)
                    conf.assert_66_locale_selector(page)
                switch_fn("de-CH")
                conf.assert_de_ch_zero_eszett(page, page.evaluate("() => window.__FIXTURE.getMergedStrings()"))
                for delta, key, needle in (
                    ("en-GB", "common.about.license", "Licence"),
                    ("en-CA", "common.prefs.theme.color_label", "Colour Theme"),
                    ("en-AU", "common.about.license", "Licence"),
                    ("es-419", "common.about.check_updates", "Buscar actualizaciones"),
                    ("fr-CA", "common.prefs.language.export_template", "gabarit"),
                    ("pt-PT", "common.toolbar.about", "Acerca de"),
                ):
                    switch_fn(delta)
                    got = page.evaluate("(k) => window.CaelI18n.t(k)", key)
                    assert needle in got, f"{delta} {key}: expected {needle!r} in {got!r}"
                switch_fn("system")
                sess.wait_js(page, "() => document.documentElement.lang === 'en-US' && document.documentElement.dir === 'ltr'")

                sess.step("12-theme pack, localized names, Light/Dark/System, BiDi-safe warnings, forced-colors & reduced-motion")
                page.click('[data-prefs-tab="appearance"]')
                conf.assert_12_themes_and_localized_names(page, "#pref-color-theme", expect_localized_default_diff=False)
                page.select_option("#pref-color-theme", "nord")
                assert page.evaluate("() => document.getElementById('cael-theme-css').textContent.length > 0")
                page.click('[data-pref-mode="dark"]')
                assert page.get_attribute("html", "data-theme") == "dark"
                page.click('[data-pref-mode="light"]')
                assert page.get_attribute("html", "data-theme") == "light"
                page.check("#pref-boost-contrast")
                assert page.get_attribute("html", "data-contrast") == "high"
                page.evaluate("""() => window.__FIXTURE.setThemeWarnings([
                    { file: 'shared/bad\\u202Etheme\\u2066.css', message: 'Skipped bad theme.' }
                ])""")
                warn_text = page.locator("#pref-themes-warnings").inner_text()
                assert "shared/badtheme.css" in warn_text, warn_text
                conf.assert_no_bidi_override_leaks(page)
                page.click("#btn-themes-reload")
                assert "Themes reloaded." in page.locator("#pref-themes-status").inner_text()
                page.click("#btn-themes-export")
                assert "nord-custom.css" in page.locator("#pref-themes-status").inner_text()
                page.click('[data-prefs-tab="language"]')
                page.locator("#pref-language-select").focus()
                page.select_option("#pref-language-select", "ar")
                sess.wait_js(page, "() => document.documentElement.lang === 'ar'")
                page.click('[data-prefs-tab="appearance"]')
                conf.assert_12_themes_and_localized_names(page, "#pref-color-theme", expect_localized_default_diff=True)
                page.click('[data-prefs-tab="language"]')
                page.select_option("#pref-language-select", "fr-FR")
                sess.wait_js(page, "() => document.documentElement.lang === 'fr-FR'")
                page.click('[data-prefs-tab="appearance"]')
                conf.assert_12_themes_and_localized_names(page, "#pref-color-theme", expect_localized_default_diff=True)
                page.click('[data-prefs-tab="language"]')
                page.select_option("#pref-language-select", "system")
                sess.wait_js(page, "() => document.documentElement.lang === 'en-US'")
                conf.assert_forced_colors_and_reduced_motion(page)

                sess.step("fonts v0.5.0: live UI/content/code switching, drop-in WOFF2, and broken font fallback")
                page.click('[data-prefs-tab="appearance"]')
                page.select_option("#pref-content-font", "serif")
                page.select_option("#pref-mono-font", "Consolas")
                assert "Atkinson Hyperlegible Next" in page.evaluate("() => getComputedStyle(document.querySelector('#toolbar')).fontFamily")
                assert "Georgia" in page.evaluate("() => getComputedStyle(document.querySelector('#content-pane')).fontFamily")
                assert "Consolas" in page.evaluate("() => getComputedStyle(document.querySelector('#code-sample')).fontFamily")
                # Valid custom drop-in font.
                page.evaluate("""() => window.__FIXTURE.setUserFonts({
                    families: ['CaelDropinTest'],
                    faces: [{ id: 'valid-dropin', family: 'CaelDropinTest', weight: '200 800', style: 'normal', format: 'woff2' }],
                    warnings: [{ file: 'app/bad\\u202Efont.svg', message: 'Unsupported font extension.' }]
                })""")
                assert "app/badfont.svg" in page.locator("#pref-fonts-warnings").inner_text()
                conf.assert_no_bidi_override_leaks(page)
                page.select_option("#pref-ui-font", "CaelDropinTest")
                assert "CaelDropinTest" in page.evaluate("() => document.documentElement.style.getPropertyValue('--ui-font')")
                # Broken drop-in font 404 falls back cleanly with zero pageerror/CSP errors.
                with sess.allow_error_path("/cael/user-fonts/broken-dropin"):
                    with page.expect_response(lambda r: "/cael/user-fonts/broken-dropin" in r.url):
                        page.evaluate("""() => window.__FIXTURE.setUserFonts({
                            families: ['BrokenDropin'],
                            faces: [{ id: 'broken-dropin', family: 'BrokenDropin', weight: '400', style: 'normal', format: 'woff2' }],
                            warnings: []
                        })""")
                    page.select_option("#pref-ui-font", "BrokenDropin")
                    page.evaluate("() => document.fonts.ready")
                    page.wait_for_timeout(100)
                # Remove drop-in & reset to default clears inline CSS vars.
                page.evaluate("() => window.__FIXTURE.setUserFonts({ families: [], faces: [], warnings: [] })")
                page.select_option("#pref-ui-font", "default")
                page.select_option("#pref-content-font", "default")
                page.select_option("#pref-mono-font", "default")
                for var in ("--ui-font", "--body-font", "--content-font", "--code-font"):
                    assert page.evaluate("(v) => document.documentElement.style.getPropertyValue(v)", var) == "", var
                page.keyboard.press("Escape")
                sess.wait_js(page, "() => document.getElementById('prefs-modal').classList.contains('hidden')")

                sess.step("command palette (Ctrl+K >, @, #), keyboard nav & focus restore")
                page.locator("#btn-menu-commands").focus()
                page.keyboard.press("Control+k")
                sess.wait_js(page, "() => !document.getElementById('palette-modal').classList.contains('hidden')")
                page.fill("#palette-input", "> Preferences")
                assert page.locator(".palette-item").count() >= 1
                page.fill("#palette-input", "@nord")
                assert "Nord" in page.locator(".palette-item").first.inner_text()
                page.fill("#palette-input", "# Overview")
                assert "Overview" in page.locator(".palette-item").first.inner_text()
                conf.assert_modal_a11y_and_focus_trap(
                    page,
                    "#palette-modal",
                    "#main-content",
                    trigger_selector="#btn-menu-commands",
                    expected_role="dialog",
                    press_escape_to_close=True,
                )

                sess.step("About modal, update cooldown, safe External Link copy confirmation, alertdialog")
                page.click("#btn-menu-about")
                sess.wait_js(page, "() => !document.getElementById('about-modal').classList.contains('hidden')")
                assert page.evaluate("() => window.__FIXTURE.state.updateChecks === 0")
                page.click("#btn-check-updates")
                sess.wait_js(page, "() => document.getElementById('about-update-status').textContent.includes('up to date')")
                assert page.is_disabled("#btn-check-updates")
                # Unsafe URL is rejected without opening dialog.
                page.evaluate("() => window.__FIXTURE.openExternalLink('javascript:alert(1)')")
                assert page.locator("#app-dialog-modal").evaluate("el => el.classList.contains('hidden')")
                # Safe URL opens confirmation dialog with Copy Address.
                page.click("#btn-about-repo")
                sess.wait_js(page, "() => !document.getElementById('app-dialog-modal').classList.contains('hidden')")
                page.click('[data-dialog-choice="copy"]')
                sess.wait_js(page, "() => window.__FIXTURE.state.lastOpenedUrl === 'copied:https://github.com/cael-apps/cael-kit'")
                page.keyboard.press("Escape")
                sess.wait_js(page, "() => document.getElementById('about-modal').classList.contains('hidden')")

                # Error AppDialog must use role="alertdialog".
                page.locator("#btn-open-alert").focus()
                page.click("#btn-open-alert")
                sess.wait_js(page, "() => !document.getElementById('app-dialog-modal').classList.contains('hidden')")
                conf.assert_modal_a11y_and_focus_trap(
                    page,
                    "#app-dialog-modal",
                    "#main-content",
                    trigger_selector="#btn-open-alert",
                    expected_role="alertdialog",
                    press_escape_to_close=True,
                )

                sess.step("createVirtualGrid handles 1,000,000 rows with constant DOM pool")
                vgrid_info = page.evaluate("""() => {
                    const api = window.__FIXTURE.mountVirtualGrid(1_000_000);
                    const poolTop = api.getPoolSize();
                    const rTop = api.getVisibleRange();
                    const spacerPx = parseFloat(getComputedStyle(document.querySelector('.cael-vgrid-spacer')).height);
                    const scrollEl = document.querySelector('.cael-vgrid-scroll');
                    scrollEl.scrollTop = scrollEl.scrollHeight;
                    api.refresh();
                    const rBot = api.getVisibleRange();
                    const poolBot = api.getPoolSize();
                    api.selectRow(999_999, true);
                    const rowCountDom = document.querySelectorAll('.cael-vgrid-row').length;
                    const selRow = document.querySelector('.cael-vgrid-row.is-selected');
                    const selAttr = selRow?.getAttribute('data-row-index');
                    const sr = scrollEl.getBoundingClientRect();
                    const rr = selRow?.getBoundingClientRect();
                    const intersectsBottom = Boolean(
                        rr && rr.height > 0 && rr.bottom > sr.top && rr.top < sr.bottom
                    );
                    const sortBtn = document.querySelector('.cael-vgrid-colhead.is-sortable');
                    const sortBefore = sortBtn?.getAttribute('aria-sort');
                    sortBtn?.click();
                    const sortAfter = sortBtn?.getAttribute('aria-sort');
                    const sortState = window.__FIXTURE.state.lastVgridSort;
                    scrollEl.focus();
                    return {
                        poolTop,
                        poolBot,
                        rTop,
                        rBot,
                        spacerPx,
                        rowCountDom,
                        selAttr,
                        intersectsBottom,
                        sortBefore,
                        sortAfter,
                        sortState,
                        selected: window.__FIXTURE.state.lastVgridSelected,
                    };
                }""")
                assert vgrid_info["spacerPx"] <= 8_000_000, vgrid_info
                assert vgrid_info["poolTop"] < 60 and vgrid_info["poolBot"] < 60, vgrid_info
                assert vgrid_info["rowCountDom"] < 60, vgrid_info
                assert vgrid_info["rTop"]["start"] == 0, vgrid_info
                assert vgrid_info["rBot"]["end"] == 999_999, vgrid_info
                assert vgrid_info["selAttr"] == "999999" and vgrid_info["selected"] == 999_999, vgrid_info
                assert vgrid_info["intersectsBottom"], vgrid_info
                assert vgrid_info["sortBefore"] == "ascending" and vgrid_info["sortAfter"] == "descending", vgrid_info
                assert vgrid_info["sortState"] == {"col": "idx", "asc": False}, vgrid_info
                page.keyboard.press("Home")
                sess.wait_js(
                    page,
                    "() => document.querySelector('.cael-vgrid-row.is-selected')?.getAttribute('data-row-index') === '0'",
                )
                page.evaluate("() => window.__VGRID && window.__VGRID.destroy()")

                conf.assert_no_raw_i18n_leaks(page)
                conf.assert_no_bidi_override_leaks(page)
                conf.assert_zero_errors(sess, page)

    print("ALL TIER 1 UI CHECKS PASSED", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
