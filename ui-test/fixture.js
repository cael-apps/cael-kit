(() => {
  "use strict";

  const UI = window.CaelUI;
  const I18n = window.CaelI18n;

  const LOCALES_META = Array.isArray(window.__MOCK_LOCALES_META) ? window.__MOCK_LOCALES_META : [];
  const LOCALES_RAW = window.__MOCK_LOCALES_RAW || {};
  const THEMES = Array.isArray(window.__MOCK_THEMES) ? window.__MOCK_THEMES : [];

  const state = {
    configLanguage: "system",
    systemLocale: "en-US",
    themeMode: "system",
    colorTheme: "default",
    boostContrast: false,
    backdropBlur: false,
    uiFont: "default",
    contentFont: "default",
    monoFont: "default",
    systemFonts: { all: ["Arial", "Georgia", "Segoe UI"], monospace: ["Consolas", "Courier New"] },
    userFonts: { families: [], faces: [], warnings: [] },
    themeWarnings: [],
    uncommittedFlag: false,
    activeTabId: "tab-1",
    tabs: [
      { id: "tab-1", title: "Overview", active: true, dirty: false },
      { id: "tab-2", title: "Notes", active: false, dirty: true },
    ],
    pinActive: false,
    zoomPercent: 100,
    lastOpenedUrl: null,
    updateChecks: 0,
    themeReloads: 0,
    themeExports: 0,
    fontReloads: 0,
    fontApi: null,
    themeApi: null,
  };

  function mergeLocaleChain(code) {
    const byCode = new Map(LOCALES_META.map((m) => [m.code, m]));
    const chain = [];
    const seen = new Set();
    let cur = code;
    while (cur && !seen.has(cur) && chain.length < 8) {
      seen.add(cur);
      chain.push(cur);
      const entry = byCode.get(cur);
      cur = entry && entry.fallback ? entry.fallback : null;
    }
    if (!seen.has("en-US") && LOCALES_RAW["en-US"]) chain.push("en-US");
    const out = {};
    for (const c of chain.reverse()) {
      const part = LOCALES_RAW[c];
      if (part && typeof part === "object") Object.assign(out, part);
    }
    return out;
  }

  function buildI18nPayload(configLang) {
    const requested = configLang === "system" ? state.systemLocale : configLang;
    const meta = LOCALES_META.find((m) => m.code === requested) || LOCALES_META[0] || {
      code: "en-US",
      dir: "ltr",
    };
    return {
      config_language: configLang,
      active_locale: meta.code,
      system_locale: state.systemLocale,
      dir: meta.dir || "ltr",
      available_locales: LOCALES_META.map((m) => ({ ...m })),
      strings: mergeLocaleChain(meta.code),
      locales_dir_display: "C:\\Cael\\CaelKit\\locales",
      shared_locales_dir_display: "C:\\Cael\\locales",
      load_warnings: [],
    };
  }

  function tr(key, fallback, vars) {
    const val = I18n.t(key, vars);
    return typeof val === "string" && val !== key ? val : fallback;
  }

  function applyThemeVisuals() {
    const root = document.documentElement;
    const systemDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
    const effective =
      state.themeMode === "dark" ? "dark" : state.themeMode === "light" ? "light" : systemDark ? "dark" : "light";
    root.setAttribute("data-theme", effective);
    root.setAttribute("data-theme-mode", state.themeMode);
    root.setAttribute("data-contrast", state.boostContrast ? "high" : "standard");
    root.setAttribute("data-backdrop-blur", state.backdropBlur ? "on" : "off");
    const themeObj = THEMES.find((t) => t.id === state.colorTheme) || THEMES[0];
    const styleEl = document.getElementById("cael-theme-css");
    if (styleEl) styleEl.textContent = themeObj && typeof themeObj.css === "string" ? themeObj.css : "";
  }

  function applyFonts() {
    UI.syncUserFontFaces(state.userFonts.faces || []);
    UI.applyFontPreferences({
      uiFont: state.uiFont,
      contentFont: state.contentFont,
      monoFont: state.monoFont,
      separateContentFont: true,
    });
  }

  function renderToolbar() {
    const bar = document.getElementById("toolbar");
    UI.renderStandardToolbar(bar, {
      menus: [
        { id: "file", kind: "file", label: "File" },
        { id: "edit", kind: "edit", label: "Edit" },
        { id: "view", kind: "view", label: "View" },
      ],
      onOpenMenu: (kind, anchorId, focusFirst) => {
        const items =
          kind === "file"
            ? [{ id: "mi-prefs", label: tr("common.prefs.title", "Preferences") + "…", shortcut: "Ctrl+,", onClick: () => openPrefs("appearance", false) }]
            : kind === "edit"
              ? [{ id: "mi-edit-noop", label: "Undo", shortcut: "Ctrl+Z", onClick: () => {} }]
              : [{ id: "mi-view-theme", label: tr("common.toolbar.theme_cycle_title", "Cycle Theme"), onClick: cycleTheme }];
        UI.openMenuPopover({ kind, anchorId, items, ariaLabel: kind, focusFirst });
      },
      onCommands: openPalette,
      onAbout: openAbout,
      standardActions: {
        reload: {
          id: "btn-reload",
          title: "Reload",
          ariaLabel: "Reload",
          label: "SHOULD_STRIP",
          onClick: () => {},
        },
        sidebar: {
          id: "btn-sidebar",
          title: "Sidebar",
          ariaLabel: "Sidebar",
          onClick: () => {},
        },
        find: {
          id: "btn-find",
          title: "Find",
          ariaLabel: "Find",
          onClick: () => {},
        },
      },
      secondaryActions: [
        {
          id: "btn-up",
          icon: "up",
          title: "Up",
          ariaLabel: "Up",
          onClick: () => {},
        },
      ],
      zoom: {
        percent: state.zoomPercent,
        onIn: () => {
          state.zoomPercent = Math.min(250, state.zoomPercent + 10);
          renderToolbar();
        },
        onOut: () => {
          state.zoomPercent = Math.max(50, state.zoomPercent - 10);
          renderToolbar();
        },
        onReset: () => {
          state.zoomPercent = 100;
          renderToolbar();
        },
      },
      theme: { mode: state.themeMode, onCycle: cycleTheme },
      pin: {
        active: state.pinActive,
        onToggle: () => {
          state.pinActive = !state.pinActive;
          renderToolbar();
        },
      },
    });
  }

  function renderTabs() {
    const bar = document.getElementById("tab-bar");
    UI.renderTabBar(bar, state.tabs, {
      alwaysShow: true,
      controlsId: "main-content",
      onSwitch: (id) => {
        state.activeTabId = id;
        state.tabs = state.tabs.map((t) => ({ ...t, active: t.id === id }));
        renderTabs();
      },
      onClose: (id) => {
        if (state.tabs.length < 2) return;
        state.tabs = state.tabs.filter((t) => t.id !== id);
        if (!state.tabs.some((t) => t.active)) state.tabs[0].active = true;
        renderTabs();
      },
      onReorder: (fromId, toId) => {
        const fromIdx = state.tabs.findIndex((t) => t.id === fromId);
        const toIdx = state.tabs.findIndex((t) => t.id === toId);
        if (fromIdx < 0 || toIdx < 0) return;
        const next = state.tabs.slice();
        const [moved] = next.splice(fromIdx, 1);
        next.splice(toIdx, 0, moved);
        state.tabs = next;
        renderTabs();
      },
    });
  }

  function renderStatus() {
    const bar = document.getElementById("status-bar");
    UI.renderStandardStatusBar(bar, {
      showMetrics: true,
      defaultReady: true,
      rightItems: [
        { id: "sb-item-count", text: I18n.t("common.status.items", { count: state.tabs.length }) },
      ],
    });
  }

  function renderChrome() {
    applyThemeVisuals();
    applyFonts();
    renderToolbar();
    renderTabs();
    renderStatus();
    const arrow = document.getElementById("dir-arrow-sample");
    if (arrow) arrow.innerHTML = UI.ICONS.chevronRight;
  }

  function cycleTheme() {
    state.themeMode =
      state.themeMode === "system" ? "light" : state.themeMode === "light" ? "dark" : "system";
    renderChrome();
  }

  function liveSwitchLocale(nextConfigLang, preserveOpenPrefs = true) {
    state.configLanguage = nextConfigLang;
    const payload = buildI18nPayload(nextConfigLang);
    I18n.init(payload);
    renderChrome();
    const prefs = document.getElementById("prefs-modal");
    if (preserveOpenPrefs && prefs && !prefs.classList.contains("hidden")) {
      openPrefs("language", true);
    }
  }

  function openExternalLinkDialog(url) {
    const safe = typeof url === "string" && /^https?:\/\//i.test(url.trim());
    if (!safe) {
      UI.showToast("Blocked unsafe external URL.");
      return;
    }
    const cleanUrl = url.trim();
    UI.openAppDialog(
      {
        id: 1,
        level: "info",
        title: tr("common.dialog.external_link_title", "Open External Link"),
        message: tr(
          "common.dialog.external_link_message",
          "Open this external link in your default application?",
        ),
        detail: cleanUrl,
        cancel_id: "cancel",
        default_focus_id: "open",
        buttons: [
          { id: "open", label: tr("common.dialog.external_link_open", "Open in Browser"), variant: "primary" },
          { id: "copy", label: tr("common.dialog.external_link_copy", "Copy Link"), variant: "default" },
          { id: "cancel", label: tr("common.dialog.cancel", "Cancel"), variant: "default" },
        ],
      },
      (choice) => {
        if (choice === "copy") {
          state.lastOpenedUrl = `copied:${cleanUrl}`;
        } else if (choice === "open") {
          state.lastOpenedUrl = `opened:${cleanUrl}`;
        }
      },
    );
  }

  function openPrefs(activeTab = "appearance", preserveFocus = false) {
    const categories = [
      {
        id: "appearance",
        label: "Appearance",
        render: (panel) => {
          panel.textContent = "";

          const modeRow = document.createElement("div");
          modeRow.className = "prefs-row";
          const modeLabel = document.createElement("div");
          modeLabel.className = "prefs-row-label";
          modeLabel.textContent = "Theme Mode";
          const seg = document.createElement("div");
          seg.className = "seg-group three";
          ["system", "light", "dark"].forEach((mode) => {
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = `seg-btn ${state.themeMode === mode ? "active cael-active" : ""}`;
            btn.setAttribute("data-pref-mode", mode);
            btn.textContent = tr(
              `common.toolbar.theme_${mode}`,
              mode[0].toUpperCase() + mode.slice(1),
            );
            btn.addEventListener("click", () => {
              state.themeMode = mode;
              applyThemeVisuals();
              renderToolbar();
              seg.querySelectorAll(".seg-btn").forEach((b) => {
                const on = b.getAttribute("data-pref-mode") === mode;
                b.classList.toggle("active", on);
                b.classList.toggle("cael-active", on);
              });
            });
            seg.appendChild(btn);
          });
          modeRow.appendChild(modeLabel);
          modeRow.appendChild(seg);
          panel.appendChild(modeRow);

          const themeRow = document.createElement("div");
          themeRow.className = "prefs-row";
          const tLabel = document.createElement("label");
          tLabel.className = "prefs-row-label";
          tLabel.setAttribute("for", "pref-color-theme");
          tLabel.textContent = tr("common.prefs.theme.color_label", "Color Theme");
          const tSel = document.createElement("select");
          tSel.id = "pref-color-theme";
          tSel.className = "pop-select";
          UI.orderThemes(THEMES).forEach((t) => {
            const opt = document.createElement("option");
            opt.value = t.id;
            opt.textContent = UI.themeDisplayName(t);
            tSel.appendChild(opt);
          });
          tSel.value = state.colorTheme;
          tSel.addEventListener("change", () => {
            state.colorTheme = tSel.value || "default";
            applyThemeVisuals();
          });
          themeRow.appendChild(tLabel);
          themeRow.appendChild(tSel);
          panel.appendChild(themeRow);

          const contrastLabel = document.createElement("label");
          contrastLabel.className = "pop-check";
          const contrastChk = document.createElement("input");
          contrastChk.id = "pref-boost-contrast";
          contrastChk.type = "checkbox";
          contrastChk.checked = state.boostContrast;
          contrastChk.addEventListener("change", () => {
            state.boostContrast = contrastChk.checked;
            applyThemeVisuals();
          });
          contrastLabel.appendChild(contrastChk);
          contrastLabel.appendChild(document.createTextNode("Boost UI Contrast"));
          panel.appendChild(contrastLabel);

          state.themeApi = UI.buildThemeActionsSection({
            warnings: state.themeWarnings,
            deferReloadStatus: true,
            onOpenFolder: () => {},
            onExportCurrent: () => {
              state.themeExports += 1;
              state.themeApi?.updateWarnings(
                state.themeWarnings,
                tr("common.prefs.theme.exported", "Theme exported to {file}.", {
                  file: `${state.colorTheme}-custom.css`,
                }),
              );
            },
            onReload: () => {
              state.themeReloads += 1;
              state.themeApi?.updateWarnings(
                state.themeWarnings,
                tr("common.prefs.theme.reloaded", "Themes reloaded."),
              );
            },
          });
          panel.appendChild(state.themeApi.element);

          state.fontApi = UI.buildFontPrefsSection({
            showContentFont: true,
            uiFont: state.uiFont,
            contentFont: state.contentFont,
            monoFont: state.monoFont,
            systemFonts: state.systemFonts,
            userFonts: state.userFonts,
            deferReloadStatus: true,
            onUiFontChange: (val) => {
              state.uiFont = val;
              applyFonts();
            },
            onContentFontChange: (val) => {
              state.contentFont = val;
              applyFonts();
            },
            onMonoFontChange: (val) => {
              state.monoFont = val;
              applyFonts();
            },
            onOpenFontsFolder: () => {},
            onReloadFonts: () => {
              state.fontReloads += 1;
              state.fontApi?.updateLists({
                userFonts: state.userFonts,
                statusMessage: tr("common.prefs.font.reloaded", "Fonts reloaded."),
              });
              applyFonts();
            },
          });
          panel.appendChild(state.fontApi.element);
        },
      },
      {
        id: "behavior",
        label: "Behavior",
        render: (panel) => {
          panel.textContent = "";
          const lbl = document.createElement("label");
          lbl.className = "pop-check";
          const chk = document.createElement("input");
          chk.id = "pref-uncommitted-flag";
          chk.type = "checkbox";
          chk.checked = state.uncommittedFlag;
          chk.addEventListener("change", () => {
            state.uncommittedFlag = chk.checked;
          });
          lbl.appendChild(chk);
          lbl.appendChild(document.createTextNode("Preserve uncommitted preference"));
          panel.appendChild(lbl);
        },
      },
      {
        id: "performance",
        label: "Performance",
        render: (panel) => {
          panel.textContent = "";
          const lbl = document.createElement("label");
          lbl.className = "pop-check";
          const chk = document.createElement("input");
          chk.id = "pref-backdrop-blur";
          chk.type = "checkbox";
          chk.checked = state.backdropBlur;
          chk.addEventListener("change", () => {
            state.backdropBlur = chk.checked;
            applyThemeVisuals();
          });
          lbl.appendChild(chk);
          lbl.appendChild(document.createTextNode("Modal backdrop blur"));
          panel.appendChild(lbl);
        },
      },
      UI.buildLanguagePrefsCategory({
        onChange: (nextLang) => liveSwitchLocale(nextLang, true),
        onOpenFolder: () => {},
        onExportTemplate: () => {},
        onExportCurrent: () => {},
        onReload: () => {},
      }),
    ];

    UI.openPrefsModal({
      categories,
      activeTab,
      preserveFocus,
      onClose: () => {
        state.fontApi = null;
        state.themeApi = null;
      },
    });
  }

  function openAbout() {
    UI.openAboutModal({
      name: "CaelKit",
      version: "0.6.1",
      description: "Shared UI chrome, theming, localization, and accessible font runtime.",
      repoUrl: "https://github.com/cael-apps/cael-kit",
      onOpenUrl: openExternalLinkDialog,
      onCheckUpdates: () => {
        state.updateChecks += 1;
        setTimeout(() => {
          UI.setUpdateResult({
            status: "up_to_date",
            message: "You are up to date (v0.6.1).",
            retry_after_secs: 30,
          });
        }, 20);
      },
    });
  }

  function openPalette() {
    const items = [
      { mode: "commands", badge: "Cmd", title: "Open Preferences", run: () => openPrefs("appearance", false) },
      { mode: "commands", badge: "Cmd", title: "Cycle Theme Mode", run: cycleTheme },
      { mode: "headings", badge: "#", title: "Overview", run: () => {} },
      ...UI.orderThemes(THEMES).map((t) => ({
        mode: "themes",
        badge: "@",
        title: UI.themeDisplayName(t),
        sub: t.id,
        run: () => {
          state.colorTheme = t.id;
          applyThemeVisuals();
        },
      })),
    ];
    UI.openCommandPalette(items);
  }

  document.getElementById("btn-open-alert")?.addEventListener("click", () => {
    UI.openAppDialog({
      id: 42,
      level: "error",
      title: "Action Blocked",
      message: "Could not read file.",
      detail: "permission denied",
      cancel_id: "close",
      default_focus_id: "close",
      buttons: [{ id: "close", label: tr("common.dialog.close", "Close"), variant: "primary" }],
    });
  });

  UI.wireGlobalShortcuts({
    onPreferences: () => openPrefs("appearance", false),
    onCommandPalette: openPalette,
    onCycleTheme: cycleTheme,
    onEscape: () => {
      if (UI.getActivePopover()) {
        UI.closeMenuPopover(true);
        return true;
      }
      return false;
    },
  });

  window.__FIXTURE = {
    state,
    switchLocale: (code) => liveSwitchLocale(code, true),
    setThemeWarnings: (warnings) => {
      state.themeWarnings = Array.isArray(warnings) ? warnings : [];
      state.themeApi?.updateWarnings(state.themeWarnings);
    },
    setUserFonts: (userFonts) => {
      state.userFonts = userFonts || { families: [], faces: [], warnings: [] };
      state.fontApi?.updateLists({ userFonts: state.userFonts });
      applyFonts();
    },
    openExternalLink: openExternalLinkDialog,
    getMergedStrings: () => mergeLocaleChain(I18n.getLocale()),
    mountVirtualGrid: (rowCount = 1_000_000) => {
      const host = document.getElementById("vgrid-host");
      if (!host) return null;
      const api = UI.createVirtualGrid(host, {
        rowHeight: 28,
        overscan: 4,
        rowCount,
        ariaLabel: "Conformance Virtual Grid",
        columns: [
          { key: "idx", label: "Index", width: "120px", align: "end", sortable: true },
          { key: "name", label: "Name", sortable: true },
        ],
        sortCol: "idx",
        sortAsc: true,
        renderRow: (_rowEl, rowIndex, cells) => {
          cells[0].textContent = String(rowIndex);
          cells[1].textContent = `entry-${rowIndex}`;
        },
        onSelect: (idx) => {
          state.lastVgridSelected = idx;
        },
        onSort: (col, asc) => {
          state.lastVgridSort = { col, asc };
        },
      });
      window.__VGRID = api;
      return api;
    },
  };

  I18n.init(buildI18nPayload("system"));
  renderChrome();
})();
