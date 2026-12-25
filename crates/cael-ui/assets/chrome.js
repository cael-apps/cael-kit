(() => {
  "use strict";

  const CANONICAL_PREFS_TRAILING = [
    "behavior",
    "performance",
    "security",
    "print",
    "export",
    "windows",
    "desktop",
  ];

  let activeModalEl = null;
  let activeModalKeyHandler = null;
  let modalReturnFocus = null;
  const modalStack = [];
  let announceTimer = 0;
  let toastTimer = 0;
  const inertHiddenMarked = new WeakSet();

  // AppDialog state
  let activeAppDialogId = 0;
  let activeAppDialogCancelId = "cancel";
  let activeAppDialogOnResponse = null;
  let activeAppDialogSpec = null;
  const pendingAppNotices = [];

  // Prefs state
  let prefsState = null;

  // About state
  let aboutState = null;

  // Palette state
  let paletteState = null;

  // Tab bar drag cleanup
  let cleanupTabDrag = null;
  let suppressTabClickUntil = 0;

  function escapeHtml(str) {
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function safeInt(val, fallback = 0) {
    const n = Math.trunc(Number(val));
    return Number.isFinite(n) ? n : fallback;
  }

  function isSafeExternalUrl(url) {
    if (typeof url !== "string") return false;
    const trimmed = url.trim();
    return /^https?:\/\//i.test(trimmed) || /^mailto:/i.test(trimmed);
  }

  function isSafeIconUrl(url) {
    if (typeof url !== "string") return false;
    const trimmed = url.trim();
    if (!trimmed) return false;
    if (trimmed.startsWith("/") && !trimmed.startsWith("//")) return true;
    return (
      /^(https?:|cael:|caelapp:)/i.test(trimmed) ||
      /^data:image\/(png|jpeg|webp);base64,/i.test(trimmed)
    );
  }

  function prefersReducedMotion() {
    return (
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    );
  }

  function ensureElement(id, createFn, parentSelector) {
    let el = document.getElementById(id);
    if (el) return el;
    el = createFn();
    el.id = id;
    const parent =
      (parentSelector ? document.querySelector(parentSelector) : null) ||
      document.getElementById("app-root") ||
      document.body;
    if (parent) parent.appendChild(el);
    return el;
  }

  function announce(message) {
    if (!message) return;
    const el = ensureElement("sr-announcer", () => {
      const div = document.createElement("div");
      div.className = "sr-only";
      div.setAttribute("role", "status");
      div.setAttribute("aria-live", "polite");
      div.setAttribute("aria-atomic", "true");
      return div;
    });
    if (!el) return;
    if (announceTimer) {
      clearTimeout(announceTimer);
      announceTimer = 0;
    }
    el.textContent = "";
    announceTimer = setTimeout(() => {
      announceTimer = 0;
      el.textContent = String(message);
    }, 30);
  }

  function safeFocusFallback(fallback) {
    if (fallback && fallback instanceof HTMLElement && fallback.isConnected) {
      return fallback;
    }
    if (typeof fallback === "string") {
      const bySel = document.querySelector(fallback);
      if (bySel instanceof HTMLElement) return bySel;
    }
    return (
      document.querySelector('[role="main"]') ||
      document.getElementById("main-content") ||
      document.getElementById("reader-pane") ||
      document.getElementById("empty-state") ||
      document.body
    );
  }

  function restoreFocusTarget(target, fallback) {
    const resolved =
      target && target instanceof HTMLElement && target.isConnected && target !== document.body
        ? target
        : safeFocusFallback(fallback);
    if (resolved && typeof resolved.focus === "function") {
      resolved.focus({ preventScroll: true });
    }
  }

  function getFocusableElements(root) {
    if (!root) return [];
    const selector =
      'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
    return Array.from(root.querySelectorAll(selector)).filter((el) => {
      if (el.closest(".hidden")) return false;
      return el.getClientRects().length > 0;
    });
  }

  function collectOpenModals(opts = {}) {
    const set = new Set();
    if (Array.isArray(opts.modalIds)) {
      opts.modalIds.forEach((id) => {
        const el = document.getElementById(id);
        if (el && !el.classList.contains("hidden")) set.add(el);
      });
    }
    const sel = opts.modalSelector || '[aria-modal="true"]';
    document.querySelectorAll(sel).forEach((el) => {
      if (!el.classList.contains("hidden")) set.add(el);
    });
    if (activeModalEl && !activeModalEl.classList.contains("hidden") && !set.has(activeModalEl)) {
      set.add(activeModalEl);
    }
    return Array.from(set);
  }

  function setNodeInertState(el, inert) {
    if (!el || !(el instanceof HTMLElement)) return;
    if (inert) {
      el.inert = true;
      if (!el.hasAttribute("aria-hidden")) {
        el.setAttribute("aria-hidden", "true");
        inertHiddenMarked.add(el);
      }
    } else {
      el.inert = false;
      if (inertHiddenMarked.has(el)) {
        el.removeAttribute("aria-hidden");
        inertHiddenMarked.delete(el);
      }
    }
  }

  function isAnnouncerElement(el) {
    return (
      el.id === "sr-announcer" || (el.hasAttribute("aria-live") && el.classList.contains("sr-only"))
    );
  }

  function syncModalBackgroundInert(opts = {}) {
    const rootEl =
      opts.rootEl instanceof HTMLElement
        ? opts.rootEl
        : (opts.rootSelector ? document.querySelector(opts.rootSelector) : null) ||
          document.getElementById("app-root") ||
          document.body;
    const openModals = collectOpenModals(opts);
    const topModal =
      activeModalEl && !activeModalEl.classList.contains("hidden")
        ? activeModalEl
        : openModals.length > 0
          ? openModals[openModals.length - 1]
          : null;
    const anyModalOpen = Boolean(topModal);

    if (rootEl) {
      Array.from(rootEl.children).forEach((child) => {
        if (!(child instanceof HTMLElement)) return;
        if (isAnnouncerElement(child)) return;
        if (openModals.includes(child)) {
          setNodeInertState(child, anyModalOpen && child !== topModal);
          return;
        }
        if (topModal && child.contains(topModal)) {
          setNodeInertState(child, false);
          let cur = topModal;
          while (cur && cur !== child && cur.parentElement) {
            const parent = cur.parentElement;
            Array.from(parent.children).forEach((sib) => {
              if (!(sib instanceof HTMLElement)) return;
              if (sib === cur || isAnnouncerElement(sib)) return;
              if (openModals.includes(sib)) {
                setNodeInertState(sib, sib !== topModal);
              } else {
                setNodeInertState(sib, anyModalOpen);
              }
            });
            cur = parent;
          }
          return;
        }
        setNodeInertState(child, anyModalOpen);
      });
    }

    if (rootEl && rootEl !== document.body && document.body) {
      Array.from(document.body.children).forEach((child) => {
        if (!(child instanceof HTMLElement)) return;
        if (child === rootEl || child.contains(rootEl) || isAnnouncerElement(child)) return;
        if (openModals.includes(child)) {
          setNodeInertState(child, anyModalOpen && child !== topModal);
        } else if (topModal && child.contains(topModal)) {
          setNodeInertState(child, false);
        } else {
          setNodeInertState(child, anyModalOpen);
        }
      });
    }

    openModals.forEach((m) => {
      setNodeInertState(m, anyModalOpen && m !== topModal);
    });
  }

  function activateModal(modalEl, initialFocusSelector, opts = {}) {
    if (!modalEl) return;
    if (
      !opts.preserveReturnFocus &&
      !activeModalEl &&
      document.activeElement instanceof HTMLElement &&
      document.activeElement !== document.body
    ) {
      modalReturnFocus = document.activeElement;
    }
    if (activeModalKeyHandler) {
      document.removeEventListener("keydown", activeModalKeyHandler, true);
      activeModalKeyHandler = null;
    }
    const existingIdx = modalStack.indexOf(modalEl);
    if (existingIdx >= 0) modalStack.splice(existingIdx, 1);
    modalStack.push(modalEl);
    activeModalEl = modalEl;
    syncModalBackgroundInert(opts);

    activeModalKeyHandler = (e) => {
      if (!activeModalEl || activeModalEl.classList.contains("hidden")) return;
      if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.metaKey) {
        if (activeModalEl.id === "app-dialog-modal") {
          e.preventDefault();
          e.stopPropagation();
          closeAppDialog(activeAppDialogCancelId);
          return;
        }
        if (activeModalEl.id === "palette-modal") {
          e.preventDefault();
          e.stopPropagation();
          closeCommandPalette(true);
          return;
        }
        if (activeModalEl.id === "prefs-modal") {
          e.preventDefault();
          e.stopPropagation();
          closePrefsModal(true);
          return;
        }
        if (activeModalEl.id === "about-modal") {
          e.preventDefault();
          e.stopPropagation();
          closeAboutModal(true);
          return;
        }
        if (typeof opts.onEscape === "function") {
          e.preventDefault();
          e.stopPropagation();
          opts.onEscape(e);
          return;
        }
      }
      if (e.key !== "Tab") return;
      const focusables = getFocusableElements(activeModalEl);
      if (focusables.length === 0) {
        e.preventDefault();
        return;
      }
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const cur = document.activeElement;
      if (!activeModalEl.contains(cur)) {
        e.preventDefault();
        first.focus();
        return;
      }
      if (e.shiftKey && cur === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && cur === last) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", activeModalKeyHandler, true);

    requestAnimationFrame(() => {
      if (!activeModalEl || activeModalEl !== modalEl || modalEl.classList.contains("hidden")) {
        return;
      }
      const preferred = initialFocusSelector ? modalEl.querySelector(initialFocusSelector) : null;
      const target = preferred || getFocusableElements(modalEl)[0];
      if (target && typeof target.focus === "function") {
        target.focus();
      } else {
        modalEl.setAttribute("tabindex", "-1");
        modalEl.focus();
      }
    });
  }

  function deactivateModal(modalEl, restoreFocus = true, opts = {}) {
    const stackIdx = modalStack.indexOf(modalEl);
    if (stackIdx >= 0) modalStack.splice(stackIdx, 1);
    for (let i = modalStack.length - 1; i >= 0; i--) {
      const m = modalStack[i];
      if (!m || !m.isConnected || m.classList.contains("hidden")) {
        modalStack.splice(i, 1);
      }
    }
    if (activeModalEl === modalEl) {
      if (activeModalKeyHandler) {
        document.removeEventListener("keydown", activeModalKeyHandler, true);
        activeModalKeyHandler = null;
      }
      activeModalEl = null;
    }
    const openModals = collectOpenModals(opts);
    const nextModal =
      modalStack.length > 0
        ? modalStack[modalStack.length - 1]
        : openModals.length > 0
          ? openModals[openModals.length - 1]
          : null;
    if (nextModal) {
      activateModal(nextModal, null, {
        ...opts,
        preserveReturnFocus: true,
      });
      return;
    }
    syncModalBackgroundInert(opts);
    if (modalReturnFocus) {
      const target = modalReturnFocus;
      modalReturnFocus = null;
      if (restoreFocus) {
        restoreFocusTarget(target, opts.fallbackFocus);
      }
    }
  }

  function postIpcFallback(action, payload) {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify({ action, ...payload }));
    }
  }

  // --- App Dialog ---
  function closeAppDialog(choice) {
    const modal = document.getElementById("app-dialog-modal");
    const id = activeAppDialogId;
    const spec = activeAppDialogSpec;
    const onResponse = activeAppDialogOnResponse;
    const resolvedChoice = choice !== undefined ? String(choice) : activeAppDialogCancelId;
    activeAppDialogId = 0;
    activeAppDialogOnResponse = null;
    activeAppDialogSpec = null;

    if (modal && !modal.classList.contains("hidden")) {
      modal.classList.add("hidden");
      modal.innerHTML = "";
      deactivateModal(modal, true);
    }
    if (typeof onResponse === "function") {
      onResponse(resolvedChoice, spec);
    } else if (id > 0) {
      postIpcFallback("dialog_response", { id, choice: resolvedChoice });
    }
    if (pendingAppNotices.length > 0) {
      setTimeout(() => {
        const curModal = document.getElementById("app-dialog-modal");
        if (
          activeAppDialogId === 0 &&
          curModal &&
          curModal.classList.contains("hidden") &&
          pendingAppNotices.length > 0
        ) {
          const next = pendingAppNotices.shift();
          if (next) openAppDialog(next.spec, next.onResponse);
        }
      }, 80);
    }
  }

  function openAppDialog(spec, onResponse) {
    if (!spec || typeof spec !== "object") return;
    const modal = ensureElement("app-dialog-modal", () => {
      const div = document.createElement("div");
      div.className = "cael-modal-backdrop hidden";
      div.setAttribute("aria-modal", "true");
      div.setAttribute("role", "dialog");
      div.setAttribute("aria-labelledby", "app-dialog-title");
      return div;
    });
    const incomingId = Math.max(0, safeInt(spec.id, 0));
    if (incomingId === 0 && activeAppDialogId > 0 && !modal.classList.contains("hidden")) {
      if (pendingAppNotices.length < 8) {
        pendingAppNotices.push({ spec, onResponse });
      }
      return;
    }

    const level =
      spec.level === "error" || spec.level === "warning" || spec.level === "info"
        ? spec.level
        : "info";
    const iconSvg =
      level === "error"
        ? '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M2.343 13.657A8 8 0 1 1 13.658 2.343 8 8 0 0 1 2.343 13.657ZM6.03 4.97a.751.751 0 0 0-1.042.018.751.751 0 0 0-.018 1.042L6.94 8 4.97 9.97a.749.749 0 0 0 .326 1.275.749.749 0 0 0 .734-.215L8 9.06l1.97 1.97a.749.749 0 0 0 1.275-.326.749.749 0 0 0-.215-.734L9.06 8l1.97-1.97a.749.749 0 0 0-.326-1.275.749.749 0 0 0-.734.215L8 6.94Z"/></svg>'
        : level === "warning"
          ? '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M6.457 1.047c.659-1.234 2.427-1.234 3.086 0l6.082 11.378A1.75 1.75 0 0 1 14.082 15H1.918a1.75 1.75 0 0 1-1.543-2.575Zm1.763.707a.25.25 0 0 0-.44 0L1.698 13.132a.25.25 0 0 0 .22.368h12.164a.25.25 0 0 0 .22-.368Zm.53 3.996v2.5a.75.75 0 0 1-1.5 0v-2.5a.75.75 0 0 1 1.5 0ZM9 11a1 1 0 1 1-2 0 1 1 0 0 1 2 0Z"/></svg>'
          : '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M0 8a8 8 0 1 1 16 0A8 8 0 0 1 0 8Zm8-6.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13ZM6.5 7.75A.75.75 0 0 1 7.25 7h1a.75.75 0 0 1 .75.75v2.75h.25a.75.75 0 0 1 0 1.5h-2a.75.75 0 0 1 0-1.5h.25v-2h-.25a.75.75 0 0 1-.75-.75ZM8 6a1 1 0 1 1 0-2 1 1 0 0 1 0 2Z"/></svg>';

    const rawButtons =
      Array.isArray(spec.buttons) && spec.buttons.length > 0
        ? spec.buttons
        : [{ id: "ok", label: "Close", variant: "primary" }];
    const defaultFocusId = String(spec.default_focus_id || rawButtons[0].id || "ok");
    activeAppDialogId = incomingId;
    activeAppDialogCancelId = String(spec.cancel_id || "cancel");
    activeAppDialogOnResponse = typeof onResponse === "function" ? onResponse : null;
    activeAppDialogSpec = spec;

    const buttonsHtml = rawButtons
      .map((btn) => {
        const choiceId = String(btn.id || "ok");
        const label = String(btn.label || "Close");
        const cls =
          btn.variant === "primary"
            ? "about-btn about-btn-primary"
            : btn.variant === "danger"
              ? "about-btn cael-btn-danger"
              : "about-btn";
        const idAttr = choiceId === defaultFocusId ? ' id="app-dialog-default-btn"' : "";
        return `<button class="${cls}"${idAttr} type="button" data-dialog-choice="${escapeHtml(choiceId)}">${escapeHtml(label)}</button>`;
      })
      .join("");

    const detailText = typeof spec.detail === "string" && spec.detail.length > 0 ? spec.detail : "";
    const detailHtml = detailText
      ? `<div class="cael-dialog-detail app-dialog-detail" tabindex="0">${escapeHtml(detailText)}</div>`
      : "";

    modal.classList.add("cael-modal-backdrop");
    modal.setAttribute("role", level === "error" || level === "warning" ? "alertdialog" : "dialog");
    modal.setAttribute("aria-modal", "true");
    modal.setAttribute("aria-labelledby", "app-dialog-title");
    modal.setAttribute("aria-describedby", "app-dialog-message");
    modal.innerHTML = `
      <div class="cael-modal-card app-dialog-card">
        <div class="app-dialog-header">
          <div class="app-dialog-title-wrap">
            <span class="app-dialog-icon level-${level}" aria-hidden="true">${iconSvg}</span>
            <h2 id="app-dialog-title">${escapeHtml(spec.title || "Notice")}</h2>
          </div>
          <button class="tb-btn" id="app-dialog-close" type="button" title="Close (Esc)" aria-label="Close dialog">✕</button>
        </div>
        <p class="app-dialog-message" id="app-dialog-message">${escapeHtml(spec.message || "")}</p>
        ${detailHtml}
        <div class="app-dialog-actions">${buttonsHtml}</div>
      </div>
    `;
    modal.classList.remove("hidden");
    modal.onclick = (e) => {
      if (e.target === modal) closeAppDialog(activeAppDialogCancelId);
    };
    modal.querySelector("#app-dialog-close")?.addEventListener("click", () => {
      closeAppDialog(activeAppDialogCancelId);
    });
    modal.querySelectorAll("[data-dialog-choice]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const choice = btn.getAttribute("data-dialog-choice") || activeAppDialogCancelId;
        closeAppDialog(choice);
      });
    });
    activateModal(modal, "#app-dialog-default-btn");
  }

  // --- Preferences Modal ---
  function orderPrefsCategories(categories) {
    if (!Array.isArray(categories)) return [];
    const list = categories.filter((c) => c && typeof c.id === "string");
    const byId = new Map();
    list.forEach((c) => {
      byId.set(c.id, c);
    });
    const ordered = [];
    const used = new Set();
    const pushIfPresent = (id) => {
      if (byId.has(id) && !used.has(id)) {
        used.add(id);
        ordered.push(byId.get(id));
      }
    };
    pushIfPresent("appearance");
    list.forEach((c) => {
      if (c.id !== "appearance" && !CANONICAL_PREFS_TRAILING.includes(c.id) && !used.has(c.id)) {
        used.add(c.id);
        ordered.push(c);
      }
    });
    CANONICAL_PREFS_TRAILING.forEach((id) => {
      pushIfPresent(id);
    });
    return ordered;
  }

  function capturePrefsFocusSelector(modal) {
    const active = document.activeElement;
    if (!(active instanceof HTMLElement) || !modal.contains(active)) return null;
    if (active.id) return `#${CSS.escape(active.id)}`;
    const tabAttr = active.getAttribute("data-prefs-tab");
    if (tabAttr) return `[data-prefs-tab="${CSS.escape(tabAttr)}"]`;
    for (const attr of Array.from(active.attributes)) {
      if (attr.name.startsWith("data-pref-") && attr.value) {
        return `[${attr.name}="${CSS.escape(attr.value)}"]`;
      }
    }
    return null;
  }

  function closePrefsModal(restoreFocus = true) {
    const modal = document.getElementById("prefs-modal");
    const onClose = prefsState?.onClose;
    prefsState = null;
    if (!modal) return;
    const wasOpen = !modal.classList.contains("hidden");
    modal.classList.add("hidden");
    modal.innerHTML = "";
    if (wasOpen) deactivateModal(modal, restoreFocus);
    if (typeof onClose === "function") onClose();
  }

  function renderPrefsModal(isInitialOpen) {
    if (!prefsState) return;
    const modal = ensureElement("prefs-modal", () => {
      const div = document.createElement("div");
      div.className = "cael-modal-backdrop hidden";
      div.setAttribute("aria-modal", "true");
      div.setAttribute("role", "dialog");
      div.setAttribute("aria-labelledby", "prefs-modal-title");
      return div;
    });
    const restoreSelector = isInitialOpen ? null : capturePrefsFocusSelector(modal);
    const categories = prefsState.categories;
    if (categories.length === 0) return;
    if (!categories.some((c) => c.id === prefsState.activeTab)) {
      prefsState.activeTab = categories[0].id;
    }

    const activeCat = categories.find((c) => c.id === prefsState.activeTab) || categories[0];
    const navHtml = categories
      .map((c) => {
        const isCur = c.id === activeCat.id;
        return `<button class="prefs-nav-btn ${isCur ? "active cael-active" : ""}" data-prefs-tab="${escapeHtml(c.id)}" type="button" ${isCur ? 'aria-current="page"' : ""}>${escapeHtml(c.label || c.id)}</button>`;
      })
      .join("");

    modal.classList.add("cael-modal-backdrop");
    modal.setAttribute("role", "dialog");
    modal.setAttribute("aria-modal", "true");
    modal.setAttribute("aria-labelledby", "prefs-modal-title");
    modal.innerHTML = `
      <div class="cael-modal-card prefs-card">
        <div class="prefs-header">
          <h2 id="prefs-modal-title">${escapeHtml(prefsState.title || "Preferences")}</h2>
          <button class="tb-btn" id="prefs-close" title="Close (Esc)" aria-label="Close preferences" type="button">✕</button>
        </div>
        <div class="prefs-body">
          <nav class="prefs-nav" aria-label="Preference sections">${navHtml}</nav>
          <div class="prefs-panel" id="prefs-panel"></div>
        </div>
      </div>
    `;
    modal.classList.remove("hidden");

    const panel = modal.querySelector("#prefs-panel");
    const ctx = {
      activeTab: activeCat.id,
      setActiveTab: (id) => {
        if (!prefsState) return;
        prefsState.activeTab = id;
        renderPrefsModal(false);
      },
      rerender: () => {
        renderPrefsModal(false);
      },
      close: (restore = true) => closePrefsModal(restore),
    };

    if (panel) {
      if (typeof activeCat.render === "function") {
        const out = activeCat.render(panel, ctx);
        if (typeof out === "string") {
          panel.innerHTML = out;
        }
      } else if (typeof activeCat.html === "string") {
        panel.innerHTML = activeCat.html;
      }
      if (typeof activeCat.onMount === "function") {
        activeCat.onMount(panel, ctx);
      } else if (typeof activeCat.onBind === "function") {
        activeCat.onBind(panel, ctx);
      }
    }

    modal.onclick = (e) => {
      if (e.target === modal) closePrefsModal(true);
    };
    modal.querySelector("#prefs-close")?.addEventListener("click", () => closePrefsModal(true));

    const navButtons = Array.from(modal.querySelectorAll("[data-prefs-tab]"));
    navButtons.forEach((btn, idx) => {
      btn.addEventListener("click", () => {
        if (!prefsState) return;
        prefsState.activeTab = btn.getAttribute("data-prefs-tab") || categories[0].id;
        renderPrefsModal(false);
      });
      btn.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          navButtons[(idx + 1) % navButtons.length]?.focus();
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          navButtons[(idx - 1 + navButtons.length) % navButtons.length]?.focus();
        } else if (e.key === "Home") {
          e.preventDefault();
          navButtons[0]?.focus();
        } else if (e.key === "End") {
          e.preventDefault();
          navButtons[navButtons.length - 1]?.focus();
        }
      });
    });

    if (isInitialOpen) {
      activateModal(modal, "#prefs-close");
    } else if (restoreSelector) {
      const target = modal.querySelector(restoreSelector);
      if (target && !target.disabled && typeof target.focus === "function") {
        target.focus({ preventScroll: true });
      }
    }
  }

  function openPrefsModal(opts = {}) {
    const categories = orderPrefsCategories(opts.categories || []);
    const activeTab = opts.activeTab || (categories[0] ? categories[0].id : "appearance");
    prefsState = {
      title: opts.title || "Preferences",
      categories,
      activeTab,
      onClose: opts.onClose,
    };
    renderPrefsModal(true);
  }

  // --- About Modal ---
  function closeAboutModal(restoreFocus = true) {
    const modal = document.getElementById("about-modal");
    const onClose = aboutState?.onClose;
    aboutState = null;
    if (!modal) return;
    const wasOpen = !modal.classList.contains("hidden");
    modal.classList.add("hidden");
    modal.innerHTML = "";
    if (wasOpen) deactivateModal(modal, restoreFocus);
    if (typeof onClose === "function") onClose();
  }

  function openAboutModal(opts = {}) {
    const modal = ensureElement("about-modal", () => {
      const div = document.createElement("div");
      div.className = "cael-modal-backdrop hidden";
      div.setAttribute("aria-modal", "true");
      div.setAttribute("role", "dialog");
      div.setAttribute("aria-labelledby", "about-modal-title");
      return div;
    });
    aboutState = opts;
    const name = String(opts.name || "CaelApp");
    const ver = String(opts.version || "0.1.0");
    const desc = String(opts.description || "");
    const credits = String(opts.credits || "Licensed under MIT.");
    const repoUrl = isSafeExternalUrl(opts.repoUrl) ? opts.repoUrl.trim() : "";
    const licenseUrl = isSafeExternalUrl(opts.licenseUrl) ? opts.licenseUrl.trim() : "";
    const iconUrl = isSafeIconUrl(opts.iconUrl) ? opts.iconUrl.trim() : "";
    const hasUpdater = typeof opts.onCheckUpdates === "function";

    const iconHtml = iconUrl ? `<img class="about-icon" src="${escapeHtml(iconUrl)}" alt="">` : "";
    const updateBtnHtml = hasUpdater
      ? '<button class="about-btn about-btn-primary" id="btn-check-updates" type="button">Check for Updates…</button>'
      : "";
    const repoBtnHtml = repoUrl
      ? '<button class="about-btn" id="btn-about-repo" type="button">GitHub Repository</button>'
      : "";
    const licenseBtnHtml = licenseUrl
      ? '<button class="about-btn" id="btn-about-license" type="button">License</button>'
      : "";

    modal.classList.add("cael-modal-backdrop");
    modal.setAttribute("role", "dialog");
    modal.setAttribute("aria-modal", "true");
    modal.setAttribute("aria-labelledby", "about-modal-title");
    modal.innerHTML = `
      <div class="cael-modal-card about-card">
        <div class="about-header">
          <div class="about-title-row">
            ${iconHtml}
            <h2 class="about-title" id="about-modal-title">${escapeHtml(name)}</h2>
            <span class="about-version">v${escapeHtml(ver)}</span>
          </div>
          <button class="tb-btn" id="about-close" type="button" title="Close (Esc)" aria-label="Close about dialog">✕</button>
        </div>
        ${desc ? `<p class="about-desc">${escapeHtml(desc)}</p>` : ""}
        <div class="about-actions">
          ${updateBtnHtml}
          ${repoBtnHtml}
          ${licenseBtnHtml}
        </div>
        <div class="about-update-status hidden" id="about-update-status" role="status" aria-atomic="true"></div>
        <div class="about-credits">${escapeHtml(credits)}</div>
      </div>
    `;
    modal.classList.remove("hidden");

    const openUrl = (url) => {
      if (!isSafeExternalUrl(url)) return;
      if (typeof opts.onOpenUrl === "function") {
        opts.onOpenUrl(url);
      } else {
        postIpcFallback("open_external", { url });
      }
    };

    modal.onclick = (e) => {
      if (e.target === modal) closeAboutModal(true);
    };
    modal.querySelector("#about-close")?.addEventListener("click", () => closeAboutModal(true));
    modal.querySelector("#btn-about-repo")?.addEventListener("click", () => openUrl(repoUrl));
    modal.querySelector("#btn-about-license")?.addEventListener("click", () => openUrl(licenseUrl));
    modal.querySelector("#btn-check-updates")?.addEventListener("click", () => {
      const btn = modal.querySelector("#btn-check-updates");
      const statusBox = modal.querySelector("#about-update-status");
      if (btn) btn.disabled = true;
      if (statusBox) {
        statusBox.className = "about-update-status";
        statusBox.textContent = "Checking GitHub Releases…";
      }
      opts.onCheckUpdates();
    });

    activateModal(modal, hasUpdater ? "#btn-check-updates" : "#about-close");
  }

  function setUpdateResult(res) {
    const modal = document.getElementById("about-modal");
    if (!modal || modal.classList.contains("hidden")) return;
    const btn = modal.querySelector("#btn-check-updates");
    const statusBox = modal.querySelector("#about-update-status");
    if (btn) btn.disabled = false;
    if (!statusBox || !res) return;

    const statusClass =
      res.status === "update_available"
        ? "about-update-status status-available"
        : res.status === "error"
          ? "about-update-status status-error"
          : "about-update-status";
    statusBox.className = statusClass;

    if (res.status === "update_available" && isSafeExternalUrl(res.release_url)) {
      const relUrl = res.release_url.trim();
      statusBox.innerHTML = `
        <span>${escapeHtml(res.message || "Update available.")}</span>
        <div><button class="about-btn about-btn-primary" id="btn-open-release" type="button">View Release on GitHub</button></div>
      `;
      statusBox.querySelector("#btn-open-release")?.addEventListener("click", () => {
        if (aboutState && typeof aboutState.onOpenUrl === "function") {
          aboutState.onOpenUrl(relUrl);
        } else {
          postIpcFallback("open_external", { url: relUrl });
        }
      });
    } else {
      statusBox.textContent = res.message || "Update check finished.";
    }
  }

  // --- Command Palette ---
  function scorePaletteMatch(query, title, sub = "") {
    if (!query) return 1;
    const q = query.toLowerCase();
    const t = String(title || "").toLowerCase();
    const s = String(sub || "").toLowerCase();
    if (t === q) return 1000;
    if (t.startsWith(q)) return 800 - t.length;
    if (t.includes(` ${q}`) || t.includes(`/${q}`) || t.includes(`-${q}`)) return 650 - t.length;
    if (t.includes(q)) return 500 - t.indexOf(q);
    if (s.includes(q)) return 320 - s.indexOf(q);
    const hay = `${t} ${s}`;
    let qi = 0;
    let span = 0;
    for (let i = 0; i < hay.length && qi < q.length; i++) {
      if (hay[i] === q[qi]) {
        qi++;
      } else if (qi > 0) {
        span++;
      }
    }
    if (qi === q.length) {
      return Math.max(10, 200 - span);
    }
    return 0;
  }

  function parsePaletteInput(rawQuery) {
    const trimmed = String(rawQuery || "").trim();
    if (trimmed.startsWith("#")) {
      return { mode: "headings", query: trimmed.slice(1).trim() };
    }
    if (trimmed.startsWith("@")) {
      return { mode: "themes", query: trimmed.slice(1).trim() };
    }
    if (trimmed.startsWith(">")) {
      return { mode: "commands", query: trimmed.slice(1).trim() };
    }
    return { mode: "all", query: trimmed };
  }

  function closeCommandPalette(restoreFocus = true) {
    const modal = document.getElementById("palette-modal");
    paletteState = null;
    if (!modal) return;
    const wasOpen = !modal.classList.contains("hidden");
    modal.classList.add("hidden");
    modal.innerHTML = "";
    if (wasOpen) deactivateModal(modal, restoreFocus);
  }

  function renderPaletteResults() {
    const modal = document.getElementById("palette-modal");
    if (!modal || modal.classList.contains("hidden") || !paletteState) return;
    const input = modal.querySelector("#palette-input");
    const list = modal.querySelector("#palette-list");
    const status = modal.querySelector("#palette-status");
    if (!input || !list) return;

    const parsed = parsePaletteInput(input.value);
    const provider = paletteState.provider;
    let rawItems = [];
    if (typeof provider === "function") {
      rawItems = provider(parsed.query, parsed.mode) || [];
    } else if (provider && typeof provider.getItems === "function") {
      rawItems = provider.getItems(parsed.query, parsed.mode) || [];
    } else if (Array.isArray(provider)) {
      rawItems = provider;
    }

    let items = Array.isArray(rawItems) ? rawItems : [];
    const preFiltered = Boolean(provider && typeof provider === "object" && provider.preFiltered);
    if (!preFiltered) {
      if (parsed.mode !== "all") {
        items = items.filter((it) => !it.mode || it.mode === parsed.mode);
      }
      const scored = [];
      items.forEach((it) => {
        const score = scorePaletteMatch(parsed.query, it.title, it.sub);
        if (score > 0) scored.push({ item: it, score });
      });
      if (parsed.query) {
        scored.sort((a, b) => b.score - a.score);
      }
      items = scored.slice(0, 50).map((s) => s.item);
    } else {
      items = items.slice(0, 50);
    }

    paletteState.filtered = items;
    if (paletteState.selectedIndex >= items.length) {
      paletteState.selectedIndex = 0;
    }

    if (items.length === 0) {
      list.innerHTML = '<div class="palette-empty">No matching results.</div>';
      input.removeAttribute("aria-activedescendant");
      if (status) status.textContent = "No matching results";
      return;
    }

    list.innerHTML = items
      .map((item, idx) => {
        const selected = idx === paletteState.selectedIndex;
        const badge = item.badge || "Cmd";
        return `<button class="palette-item ${selected ? "selected cael-active" : ""}" id="pal-opt-${idx}" type="button" role="option" tabindex="-1" aria-selected="${selected ? "true" : "false"}" data-pal-idx="${idx}">
          <span class="palette-item-main">
            <span class="palette-badge">${escapeHtml(badge)}</span>
            <span class="palette-title">${escapeHtml(item.title || "")}</span>
          </span>
          ${item.sub ? `<span class="palette-sub">${escapeHtml(item.sub)}</span>` : ""}
        </button>`;
      })
      .join("");

    const activeOpt = list.querySelector(`#pal-opt-${paletteState.selectedIndex}`);
    if (activeOpt) {
      input.setAttribute("aria-activedescendant", activeOpt.id);
      activeOpt.scrollIntoView({ block: "nearest" });
    }
    if (status) {
      status.textContent = `${items.length} ${items.length === 1 ? "result" : "results"}`;
    }

    list.querySelectorAll(".palette-item").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        if (!paletteState) return;
        const idx = Number(btn.getAttribute("data-pal-idx"));
        const item = paletteState.filtered[idx];
        if (!item) return;
        const restore = item.restoreFocus !== false;
        closeCommandPalette(restore);
        if (typeof item.run === "function") {
          item.run({ ctrlKey: e.ctrlKey, metaKey: e.metaKey, shiftKey: e.shiftKey });
        }
      });
    });
  }

  function updatePaletteSelection(nextIdx) {
    const modal = document.getElementById("palette-modal");
    if (!modal || !paletteState || paletteState.filtered.length === 0) return;
    const len = paletteState.filtered.length;
    paletteState.selectedIndex = ((nextIdx % len) + len) % len;
    const input = modal.querySelector("#palette-input");
    const list = modal.querySelector("#palette-list");
    if (!list) return;
    list.querySelectorAll(".palette-item").forEach((el, idx) => {
      const sel = idx === paletteState.selectedIndex;
      el.classList.toggle("selected", sel);
      el.classList.toggle("cael-active", sel);
      el.setAttribute("aria-selected", sel ? "true" : "false");
    });
    const activeOpt = list.querySelector(`#pal-opt-${paletteState.selectedIndex}`);
    if (activeOpt) {
      input?.setAttribute("aria-activedescendant", activeOpt.id);
      activeOpt.scrollIntoView({ block: "nearest" });
    }
  }

  function openCommandPalette(provider, initialPrefix = "") {
    const modal = ensureElement("palette-modal", () => {
      const div = document.createElement("div");
      div.className = "cael-modal-backdrop hidden";
      div.setAttribute("aria-modal", "true");
      div.setAttribute("role", "dialog");
      div.setAttribute("aria-label", "Command Palette");
      return div;
    });
    const placeholder =
      (provider && typeof provider === "object" && provider.placeholder) ||
      "Type to search commands, themes, or headings…";
    const hints =
      provider && typeof provider === "object" && Array.isArray(provider.hints)
        ? provider.hints
        : [
            { prefix: ">", label: "commands" },
            { prefix: "@", label: "themes" },
            { prefix: "#", label: "headings" },
          ];
    const hintsHtml = hints
      .map((h) => `<span><code>${escapeHtml(h.prefix)}</code> ${escapeHtml(h.label)}</span>`)
      .join("");

    paletteState = {
      provider,
      selectedIndex: 0,
      filtered: [],
    };

    modal.classList.add("cael-modal-backdrop");
    modal.setAttribute("role", "dialog");
    modal.setAttribute("aria-modal", "true");
    modal.setAttribute("aria-label", "Command Palette");
    modal.innerHTML = `
      <div class="cael-modal-card palette-card">
        <div class="palette-input-wrap">
          <input id="palette-input" type="text" placeholder="${escapeHtml(placeholder)}" value="${escapeHtml(initialPrefix)}" autocomplete="off" spellcheck="false" role="combobox" aria-label="Command palette" aria-expanded="true" aria-controls="palette-list" aria-autocomplete="list">
          <div class="palette-hint" aria-hidden="true">${hintsHtml}</div>
        </div>
        <div class="palette-list" id="palette-list" role="listbox" aria-label="Command palette results"></div>
        <div class="sr-only" id="palette-status" role="status" aria-live="polite" aria-atomic="true"></div>
      </div>
    `;
    modal.classList.remove("hidden");

    modal.onclick = (e) => {
      if (e.target === modal) closeCommandPalette(true);
    };

    const input = modal.querySelector("#palette-input");
    input?.addEventListener("input", () => {
      if (paletteState) paletteState.selectedIndex = 0;
      renderPaletteResults();
    });
    input?.addEventListener("keydown", (e) => {
      if (!paletteState) return;
      if (e.key === "ArrowDown") {
        e.preventDefault();
        updatePaletteSelection(paletteState.selectedIndex + 1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        updatePaletteSelection(paletteState.selectedIndex - 1);
      } else if (e.key === "Home") {
        e.preventDefault();
        updatePaletteSelection(0);
      } else if (e.key === "End") {
        e.preventDefault();
        updatePaletteSelection(paletteState.filtered.length - 1);
      } else if (e.key === "PageDown") {
        e.preventDefault();
        updatePaletteSelection(paletteState.selectedIndex + 8);
      } else if (e.key === "PageUp") {
        e.preventDefault();
        updatePaletteSelection(paletteState.selectedIndex - 8);
      } else if (e.key === "Enter") {
        e.preventDefault();
        const chosen = paletteState.filtered[paletteState.selectedIndex];
        if (!chosen) return;
        const restore = chosen.restoreFocus !== false;
        closeCommandPalette(restore);
        if (typeof chosen.run === "function") {
          chosen.run({ ctrlKey: e.ctrlKey, metaKey: e.metaKey, shiftKey: e.shiftKey });
        }
      }
    });

    renderPaletteResults();
    activateModal(modal, "#palette-input");
  }

  // --- Roving-tabindex Tab Bar ---
  function renderTabBar(containerEl, tabs, opts = {}) {
    const bar = typeof containerEl === "string" ? document.querySelector(containerEl) : containerEl;
    if (!bar) return;

    if (typeof cleanupTabDrag === "function") {
      cleanupTabDrag();
    }

    const prevActiveEl =
      document.activeElement instanceof HTMLElement && bar.contains(document.activeElement)
        ? document.activeElement
        : null;
    const prevFocusWasAdd = prevActiveEl?.id === "btn-new-tab";
    const prevFocusTabId = prevActiveEl?.getAttribute("data-tab-id");

    const list = Array.isArray(tabs) ? tabs : [];
    if (list.length < 2 && !opts.alwaysShow) {
      bar.classList.add("hidden");
      bar.innerHTML = "";
      return;
    }

    bar.classList.remove("hidden");
    const controlsId = opts.controlsId ? String(opts.controlsId) : "";
    const hasActive = list.some((t) => t.active);

    const itemsHtml = list
      .map((t, idx) => {
        const tabId = String(t.id);
        const isActive = Boolean(t.active) || (!hasActive && idx === 0);
        const title = String(t.title || "Untitled");
        const tooltip = String(t.file_path || title);
        const dirtyDot = t.dirty
          ? '<span class="tab-dirty-dot" aria-hidden="true">●</span><span class="sr-only"> (unsaved changes)</span>'
          : "";
        const closeLabel = t.dirty
          ? `Close ${escapeHtml(title)} (unsaved changes)`
          : `Close ${escapeHtml(title)}`;
        const controlsAttr = controlsId ? ` aria-controls="${escapeHtml(controlsId)}"` : "";
        return `<div class="tab-wrapper ${isActive ? "active cael-active" : ""}" data-wrap-tab-id="${escapeHtml(tabId)}">
          <button class="tab-item ${isActive ? "active cael-active" : ""}" data-tab-id="${escapeHtml(tabId)}" type="button" role="tab" aria-selected="${isActive ? "true" : "false"}"${controlsAttr} aria-keyshortcuts="Delete Control+W" tabindex="${isActive ? "0" : "-1"}" title="${escapeHtml(tooltip)}">
            ${dirtyDot}<span class="tab-title">${escapeHtml(title)}</span>
          </button>
          ${list.length >= 2 ? `<button class="tab-close" type="button" tabindex="-1" data-close-id="${escapeHtml(tabId)}" title="Close Tab (Ctrl+W)" aria-label="${closeLabel}">×</button>` : ""}
        </div>`;
      })
      .join("");

    const addBtnHtml =
      opts.showNewTab !== false && typeof opts.onNewTab === "function"
        ? '<button class="tab-add-btn" id="btn-new-tab" type="button" title="New Tab (Ctrl+T)" aria-label="New tab">+</button>'
        : "";
    bar.innerHTML = itemsHtml + addBtnHtml;

    const tabWrappers = Array.from(bar.querySelectorAll(".tab-wrapper"));
    const tabEls = Array.from(bar.querySelectorAll(".tab-item"));

    const focusTab = (targetIdx) => {
      if (tabEls.length === 0) return;
      const clamped = ((targetIdx % tabEls.length) + tabEls.length) % tabEls.length;
      tabEls.forEach((b, bIdx) => {
        b.setAttribute("tabindex", bIdx === clamped ? "0" : "-1");
      });
      tabEls[clamped]?.focus();
    };

    tabEls.forEach((el, idx) => {
      const wrapEl = tabWrappers[idx] || el;
      const rawId = el.getAttribute("data-tab-id");
      const tabObj = list[idx];
      const tabId = tabObj ? tabObj.id : rawId;

      el.addEventListener("click", () => {
        if (Date.now() < suppressTabClickUntil) return;
        if (!el.classList.contains("active") && typeof opts.onSwitch === "function") {
          opts.onSwitch(tabId);
        }
      });

      wrapEl.addEventListener("auxclick", (e) => {
        if (e.button === 1 && list.length >= 2 && typeof opts.onClose === "function") {
          e.preventDefault();
          opts.onClose(tabId);
        }
      });

      if (list.length >= 2 && typeof opts.onReorder === "function") {
        wrapEl.addEventListener("pointerdown", (e) => {
          if (e.button !== 0) return;
          if (e.target instanceof Element && e.target.closest(".tab-close")) return;
          if (typeof cleanupTabDrag === "function") cleanupTabDrag();

          const fromId = tabId;
          const fromIdx = idx;
          const startX = e.clientX;
          const startY = e.clientY;
          let started = false;
          let targetId = null;

          const cleanup = () => {
            window.removeEventListener("pointermove", onMove);
            window.removeEventListener("pointerup", onUp);
            window.removeEventListener("pointercancel", onCancel);
            window.removeEventListener("keydown", onKey, true);
            cleanupTabDrag = null;
            wrapEl.classList.remove("tab-dragging");
            tabWrappers.forEach((t) => {
              t.classList.remove("tab-drop-before", "tab-drop-after");
            });
            document.body.classList.remove("tabs-reordering");
          };

          const onMove = (ev) => {
            if (!started) {
              if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 5) return;
              started = true;
              wrapEl.classList.add("tab-dragging");
              document.body.classList.add("tabs-reordering");
            }
            const rects = tabWrappers.map((t) => t.getBoundingClientRect());
            let candIdx = rects.findIndex((r) => ev.clientX >= r.left && ev.clientX <= r.right);
            if (candIdx === -1 && rects.length > 0) {
              if (ev.clientX < rects[0].left) {
                candIdx = 0;
              } else if (ev.clientX > rects[rects.length - 1].right) {
                candIdx = rects.length - 1;
              } else {
                let bestDist = Infinity;
                rects.forEach((r, rIdx) => {
                  const mid = (r.left + r.right) / 2;
                  const dist = Math.abs(ev.clientX - mid);
                  if (dist < bestDist) {
                    bestDist = dist;
                    candIdx = rIdx;
                  }
                });
              }
            }
            tabWrappers.forEach((t) => {
              t.classList.remove("tab-drop-before", "tab-drop-after");
            });
            if (candIdx >= 0 && candIdx !== fromIdx) {
              const candEl = tabWrappers[candIdx];
              const candObj = list[candIdx];
              targetId = candObj ? candObj.id : candEl.getAttribute("data-wrap-tab-id");
              candEl.classList.add(candIdx < fromIdx ? "tab-drop-before" : "tab-drop-after");
            } else {
              targetId = null;
            }
          };

          const onUp = (ev) => {
            if (ev.button !== 0) return;
            const didStart = started;
            const dropTarget = targetId;
            cleanup();
            if (didStart) {
              suppressTabClickUntil = Date.now() + 250;
              if (dropTarget !== null && dropTarget !== fromId) {
                opts.onReorder(fromId, dropTarget);
              }
            }
          };

          const onCancel = () => {
            if (started) suppressTabClickUntil = Date.now() + 250;
            cleanup();
          };

          const onKey = (ev) => {
            if (ev.key === "Escape") {
              ev.preventDefault();
              ev.stopPropagation();
              if (started) suppressTabClickUntil = Date.now() + 250;
              cleanup();
            }
          };

          cleanupTabDrag = cleanup;
          window.addEventListener("pointermove", onMove);
          window.addEventListener("pointerup", onUp);
          window.addEventListener("pointercancel", onCancel);
          window.addEventListener("keydown", onKey, true);
        });
      }

      el.addEventListener("keydown", (e) => {
        if (e.target !== el) return;
        if (e.altKey && e.shiftKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
          if (list.length >= 2 && typeof opts.onReorder === "function") {
            const targetIdx = idx + (e.key === "ArrowLeft" ? -1 : 1);
            if (targetIdx >= 0 && targetIdx < list.length) {
              e.preventDefault();
              opts.onReorder(tabId, list[targetIdx].id);
              announce(e.key === "ArrowLeft" ? "Moved tab left." : "Moved tab right.");
            }
          }
        } else if (e.key === "ArrowRight") {
          e.preventDefault();
          focusTab(idx + 1);
        } else if (e.key === "ArrowLeft") {
          e.preventDefault();
          focusTab(idx - 1);
        } else if (e.key === "Home") {
          e.preventDefault();
          focusTab(0);
        } else if (e.key === "End") {
          e.preventDefault();
          focusTab(tabEls.length - 1);
        } else if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          if (!el.classList.contains("active") && typeof opts.onSwitch === "function") {
            opts.onSwitch(tabId);
          }
        } else if (e.key === "Delete" && list.length >= 2 && typeof opts.onClose === "function") {
          e.preventDefault();
          opts.onClose(tabId);
        }
      });
    });

    bar.querySelectorAll(".tab-close").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        if (typeof opts.onClose !== "function") return;
        const rawCloseId = btn.getAttribute("data-close-id");
        const matched = list.find((t) => String(t.id) === rawCloseId);
        opts.onClose(matched ? matched.id : rawCloseId);
      });
    });

    bar.querySelector("#btn-new-tab")?.addEventListener("click", () => {
      if (typeof opts.onNewTab === "function") opts.onNewTab();
    });

    if (prevFocusWasAdd) {
      bar.querySelector("#btn-new-tab")?.focus({ preventScroll: true });
    } else if (prevFocusTabId) {
      const target =
        bar.querySelector(`.tab-item[data-tab-id="${CSS.escape(prevFocusTabId)}"]`) ||
        bar.querySelector('.tab-item[tabindex="0"]');
      target?.focus({ preventScroll: true });
    }
  }

  // --- Toast Notifications ---
  function showToast(message, opts = {}) {
    if (!message) return;
    const el = ensureElement(
      "cael-toast",
      () => {
        const div = document.createElement("div");
        div.className = "cael-toast";
        div.setAttribute("aria-hidden", "true");
        return div;
      },
      "body",
    );
    el.textContent = String(message);
    el.classList.add("visible");
    if (toastTimer) clearTimeout(toastTimer);
    const duration = Math.max(800, safeInt(opts.durationMs, 3200));
    toastTimer = setTimeout(() => {
      toastTimer = 0;
      el.classList.remove("visible");
    }, duration);
    if (opts.announce !== false) {
      announce(String(message));
    }
  }

  // --- Global Shortcuts ---
  function wireGlobalShortcuts(handlers = {}) {
    const onKeyDown = (e) => {
      if (e.key === "Escape") {
        const appDialog = document.getElementById("app-dialog-modal");
        if (appDialog && !appDialog.classList.contains("hidden")) {
          e.preventDefault();
          closeAppDialog(activeAppDialogCancelId);
          return;
        }
        const palette = document.getElementById("palette-modal");
        if (palette && !palette.classList.contains("hidden")) {
          e.preventDefault();
          closeCommandPalette(true);
          return;
        }
        const prefs = document.getElementById("prefs-modal");
        if (prefs && !prefs.classList.contains("hidden")) {
          e.preventDefault();
          closePrefsModal(true);
          return;
        }
        const about = document.getElementById("about-modal");
        if (about && !about.classList.contains("hidden")) {
          e.preventDefault();
          closeAboutModal(true);
          return;
        }
        if (typeof handlers.onEscape === "function" && handlers.onEscape(e) === true) {
          e.preventDefault();
          return;
        }
      }

      if (activeModalEl) return;

      const targetEl = e.target instanceof HTMLElement ? e.target : null;
      const inEditable = Boolean(
        targetEl &&
          targetEl.closest(
            'input, textarea, select, [contenteditable="true"], [contenteditable=""]',
          ),
      );
      const ctrl = e.ctrlKey && !e.altKey;
      const key = e.key.toLowerCase();

      if (e.key === "F6" && !e.ctrlKey && !e.altKey && !e.metaKey) {
        if (typeof handlers.onCyclePane === "function") {
          e.preventDefault();
          handlers.onCyclePane(e.shiftKey ? -1 : 1, e);
          return;
        }
      }
      if (e.key === "F11" && !e.ctrlKey && !e.altKey && !e.metaKey) {
        if (typeof handlers.onFullscreen === "function") {
          e.preventDefault();
          handlers.onFullscreen(e);
          return;
        }
      }
      if ((e.key === "F10" && e.shiftKey && !e.ctrlKey && !e.altKey) || e.key === "ContextMenu") {
        if (typeof handlers.onContextMenu === "function") {
          e.preventDefault();
          handlers.onContextMenu(e);
          return;
        }
      }
      if (ctrl && !e.shiftKey && e.key === ",") {
        if (typeof handlers.onPreferences === "function") {
          e.preventDefault();
          handlers.onPreferences(e);
          return;
        }
      }
      if (ctrl && !e.shiftKey && key === "k") {
        if (typeof handlers.onCommandPalette === "function") {
          e.preventDefault();
          handlers.onCommandPalette(e);
          return;
        }
      }
      if (ctrl && !e.shiftKey && key === "f") {
        if (typeof handlers.onFind === "function") {
          e.preventDefault();
          handlers.onFind(e);
          return;
        }
      }
      if (ctrl && e.shiftKey && key === "t") {
        if (typeof handlers.onCycleTheme === "function") {
          e.preventDefault();
          handlers.onCycleTheme(e);
          return;
        }
      }
      if (ctrl && e.shiftKey && key === "p") {
        if (typeof handlers.onAlwaysOnTop === "function") {
          e.preventDefault();
          handlers.onAlwaysOnTop(e);
          return;
        }
      }
      if (ctrl && !e.shiftKey && key === "n") {
        if (typeof handlers.onNew === "function") {
          e.preventDefault();
          handlers.onNew(e);
          return;
        }
      }
      if (ctrl && !e.shiftKey && key === "o") {
        if (typeof handlers.onOpen === "function") {
          e.preventDefault();
          handlers.onOpen(e);
          return;
        }
      }
      if (ctrl && !e.shiftKey && key === "s") {
        if (typeof handlers.onSave === "function") {
          e.preventDefault();
          handlers.onSave(e);
          return;
        }
      }
      if (ctrl && e.shiftKey && key === "s") {
        if (typeof handlers.onSaveAs === "function") {
          e.preventDefault();
          handlers.onSaveAs(e);
          return;
        }
      }
      if (ctrl && !e.shiftKey && key === "t") {
        if (typeof handlers.onNewTab === "function") {
          e.preventDefault();
          handlers.onNewTab(e);
          return;
        }
      }
      if (ctrl && !e.shiftKey && key === "w") {
        if (typeof handlers.onCloseTab === "function" && handlers.onCloseTab(e) !== false) {
          e.preventDefault();
          return;
        }
      }
      if (ctrl && e.key === "Tab") {
        const fn = e.shiftKey ? handlers.onPrevTab : handlers.onNextTab;
        if (typeof fn === "function" && fn(e) !== false) {
          e.preventDefault();
          return;
        }
      }
      if (ctrl && (e.key === "=" || e.key === "+")) {
        if (typeof handlers.onZoomIn === "function") {
          e.preventDefault();
          handlers.onZoomIn(e);
          return;
        }
      }
      if (ctrl && e.key === "-") {
        if (typeof handlers.onZoomOut === "function") {
          e.preventDefault();
          handlers.onZoomOut(e);
          return;
        }
      }
      if (ctrl && e.key === "0") {
        if (typeof handlers.onZoomReset === "function") {
          e.preventDefault();
          handlers.onZoomReset(e);
          return;
        }
      }
      if (e.key === "F5" || (ctrl && !e.shiftKey && key === "r")) {
        if (typeof handlers.onReload === "function") {
          e.preventDefault();
          handlers.onReload(e);
          return;
        }
      }
      if (e.ctrlKey && e.altKey && !e.shiftKey && key === "z") {
        if (typeof handlers.onZenMode === "function") {
          e.preventDefault();
          handlers.onZenMode(e);
          return;
        }
      }
      if (
        e.key === "BrowserBack" ||
        (!inEditable && e.altKey && !e.ctrlKey && e.key === "ArrowLeft")
      ) {
        if (typeof handlers.onBack === "function") {
          e.preventDefault();
          handlers.onBack(e);
          return;
        }
      }
      if (
        e.key === "BrowserForward" ||
        (!inEditable && e.altKey && !e.ctrlKey && e.key === "ArrowRight")
      ) {
        if (typeof handlers.onForward === "function") {
          e.preventDefault();
          handlers.onForward(e);
          return;
        }
      }
      if (typeof handlers.extra === "function") {
        handlers.extra(e, { inEditable, ctrl, key });
      }
    };

    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("keydown", onKeyDown);
    };
  }

  window.CaelUI = {
    escapeHtml,
    prefersReducedMotion,
    announce,
    restoreFocusTarget,
    syncModalBackgroundInert,
    activateModal,
    deactivateModal,
    openAppDialog,
    closeAppDialog,
    openPrefsModal,
    closePrefsModal,
    openAboutModal,
    setUpdateResult,
    closeAboutModal,
    openCommandPalette,
    closeCommandPalette,
    renderTabBar,
    showToast,
    wireGlobalShortcuts,
  };
})();
