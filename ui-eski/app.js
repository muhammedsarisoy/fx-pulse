const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const ALL_CURRENCIES = ["USD", "EUR", "GBP", "TRY", "JPY", "AUD", "CAD", "CHF", "CNY", "NZD"];

const state = {
  config: null,
  calendar: { events: [], provider: "Yükleniyor", updated_at: "", error: null },
  feed: { tweets: [], updated_at: "", logged_in: false, syncing: false, mode_used: "", error: null },
  selectedAccountFilter: "ALL",
  expandedEventIds: new Set(),
};

const $ = (id) => document.getElementById(id);

function escapeHtml(str) {
  if (!str) return "";
  return String(str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function formatClock(date) {
  return date.toLocaleTimeString("tr-TR", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

function formatHm(tsMs) {
  return new Date(tsMs).toLocaleTimeString("tr-TR", { hour: "2-digit", minute: "2-digit" });
}

function formatDayHeader(tsMs) {
  const d = new Date(tsMs);
  const today = new Date();
  const tomorrow = new Date();
  tomorrow.setDate(today.getDate() + 1);

  const sameDay = (a, b) =>
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate();

  const formatted = d.toLocaleDateString("tr-TR", { weekday: "short", day: "numeric", month: "short" });
  if (sameDay(d, today)) return `Bugün — ${formatted}`;
  if (sameDay(d, tomorrow)) return `Yarın — ${formatted}`;
  return formatted;
}

function formatCountdown(deltaMs) {
  if (deltaMs <= 0) return "Şimdi";
  const totalSecs = Math.floor(deltaMs / 1000);
  const days = Math.floor(totalSecs / 86400);
  const hrs = Math.floor((totalSecs % 86400) / 3600);
  const mins = Math.floor((totalSecs % 3600) / 60);
  const secs = totalSecs % 60;

  if (days > 0) return `${days}g ${hrs}s`;
  if (hrs > 0) return `${hrs}s ${mins}d`;
  if (mins >= 10) return `${mins}d ${String(secs).padStart(2, "0")}sn`;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

function formatRelativeTime(isoStr) {
  if (!isoStr) return "";
  const ts = Date.parse(isoStr);
  if (Number.isNaN(ts)) return "";
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return `${diffSec}sn`;
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `${mins}d`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}s`;
  const days = Math.floor(hrs / 24);
  return `${days}g`;
}

function highlightTweetText(text) {
  let safe = escapeHtml(text || "");
  safe = safe.replace(/\$([A-Z]{2,6})\b/g, '<span class="hl-ticker">$$$1</span>');
  safe = safe.replace(/(^|\s)([@#][\w_]+)/g, '$1<span class="hl-tag">$2</span>');
  return safe;
}

function getFilteredCalendarEvents() {
  if (!state.config) return [];
  const cfg = state.config;
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfTomorrow = startOfToday + 86400000;
  const endOfTomorrow = startOfTomorrow + 86400000;
  const nowMs = Date.now();

  return (state.calendar.events || []).filter((ev) => {
    if (cfg.currencies.length > 0 && !cfg.currencies.includes(ev.currency)) return false;
    if (cfg.impacts.length > 0 && !cfg.impacts.includes(ev.impact)) return false;

    const ts = ev.timestamp_ms;
    switch (cfg.date_range) {
      case "today":
        return ts >= startOfToday && ts < startOfTomorrow;
      case "tomorrow":
        return ts >= startOfTomorrow && ts < endOfTomorrow;
      case "upcoming":
        // Recent 3 hours + next 48 hours
        return ts >= nowMs - 3 * 3600000 && ts <= nowMs + 48 * 3600000;
      case "week":
      default:
        return ts >= startOfToday - 86400000;
    }
  });
}

function updateNextHighImpactBanner() {
  const nowMs = Date.now();
  const curFilter = state.config?.currencies || [];
  const upcomingHigh = (state.calendar.events || [])
    .filter((ev) => ev.impact === "high" && ev.timestamp_ms > nowMs)
    .filter((ev) => curFilter.length === 0 || curFilter.includes(ev.currency))
    .sort((a, b) => a.timestamp_ms - b.timestamp_ms)[0];

  const bar = $("nextEventBar");
  if (!upcomingHigh) {
    $("nextEventCur").textContent = "FX";
    $("nextEventTitle").textContent = "Yaklaşan yüksek etkili veri yok";
    $("nextEventCountdown").textContent = "--";
    bar.classList.remove("imminent");
    return;
  }

  const delta = upcomingHigh.timestamp_ms - nowMs;
  $("nextEventCur").textContent = upcomingHigh.currency;
  $("nextEventTitle").textContent = upcomingHigh.title;
  $("nextEventCountdown").textContent = `${formatCountdown(delta)} kaldı`;
  bar.classList.toggle("imminent", delta <= 30 * 60 * 1000);
}

function renderCurrencyStrip() {
  const cfg = state.config;
  if (!cfg) return;
  const allSelected = cfg.currencies.length === 0 || cfg.currencies.length >= ALL_CURRENCIES.length;
  const html = [
    `<button class="cur-chip ${allSelected ? "active" : ""}" data-cur="ALL">TÜMÜ</button>`,
    ...ALL_CURRENCIES.map(
      (c) => `<button class="cur-chip ${cfg.currencies.includes(c) ? "active" : ""}" data-cur="${c}">${c}</button>`
    ),
  ].join("");
  $("currencyStrip").innerHTML = html;
}

function renderCalendar() {
  const list = $("calendarList");
  const events = getFilteredCalendarEvents();
  $("calCount").textContent = String(events.length);

  const updatedLabel = state.calendar.updated_at ? ` • ${formatHm(Date.parse(state.calendar.updated_at))}` : "";
  $("calProviderLabel").textContent = `Takvim: ${state.calendar.provider}${updatedLabel}`;

  let html = "";
  if (state.calendar.error) {
    html += `<div class="error-banner">${escapeHtml(state.calendar.error)}</div>`;
  }

  if (events.length === 0) {
    html += `<div class="empty-state">
      <h3>Seçili filtrelere uygun ekonomik veri yok</h3>
      <p>Üstten "Bu Hafta" seçeneğini veya döviz / etki filtrelerini genişletebilirsin.</p>
      ${state.config?.date_range !== "week" ? `<button class="btn-sm primary" id="btnSwitchWeek">Bu Haftayı Göster</button>` : ""}
    </div>`;
    list.innerHTML = html;
    $("btnSwitchWeek")?.addEventListener("click", () => {
      saveConfigPartial((c) => { c.date_range = "week"; });
    });
    return;
  }

  const nowMs = Date.now();
  let lastDayKey = "";
  let insertedNowLine = false;

  for (const ev of events) {
    const d = new Date(ev.timestamp_ms);
    const dayKey = `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
    if (dayKey !== lastDayKey) {
      html += `<div class="day-divider"><span>${escapeHtml(formatDayHeader(ev.timestamp_ms))}</span></div>`;
      lastDayKey = dayKey;
    }

    if (!insertedNowLine && ev.timestamp_ms >= nowMs) {
      html += `<div class="now-line"><span>● ŞİMDİ</span><span>${formatClock(new Date()).slice(0, 5)}</span></div>`;
      insertedNowLine = true;
    }

    const isPast = ev.timestamp_ms < nowMs;
    const expanded = state.expandedEventIds.has(ev.id);
    const delta = ev.timestamp_ms - nowMs;
    const relLabel = isPast
      ? ev.actual ? "Açıklandı" : "Geçti"
      : formatCountdown(delta);

    const actualClass = ev.actual_status ? `val-actual ${ev.actual_status}` : "val-actual";
    const actualVal = ev.actual ?? "—";
    const forecastVal = ev.forecast ?? "—";
    const prevVal = ev.previous ?? "—";

    html += `
      <div class="event-row impact-${ev.impact} ${isPast ? "past" : ""} ${expanded ? "expanded" : ""}" data-ev-id="${escapeHtml(ev.id)}">
        <div class="event-main">
          <div class="ev-time-col">
            <span class="ev-time">${formatHm(ev.timestamp_ms)}</span>
            <span class="ev-rel ${isPast ? "done" : ""}">${escapeHtml(relLabel)}</span>
          </div>
          <div class="ev-cur">${escapeHtml(ev.currency)}</div>
          <div class="ev-imp">
            <span class="imp-pill ${ev.impact}" title="Etki: ${ev.impact}">
              <span></span><span></span><span></span>
            </span>
          </div>
          <div class="ev-title-wrap">
            <div class="ev-title">${escapeHtml(ev.title)}</div>
          </div>
          <div class="ev-vals">
            <span class="${actualClass}" title="Açıklanan">${escapeHtml(actualVal)}</span>
            <span class="val-forecast" title="Beklenti">${escapeHtml(forecastVal)}</span>
            <span class="val-prev" title="Önceki">${escapeHtml(prevVal)}</span>
          </div>
        </div>
        <div class="event-detail">
          <div class="detail-meta">
            ${ev.period ? `<span>Dönem: <strong>${escapeHtml(ev.period)}</strong></span>` : ""}
            ${ev.source ? `<span>Kaynak: <strong>${escapeHtml(ev.source)}</strong></span>` : ""}
            <span>Açıklanan: <strong>${escapeHtml(actualVal)}</strong></span>
            <span>Beklenti: <strong>${escapeHtml(forecastVal)}</strong></span>
            <span>Önceki: <strong>${escapeHtml(prevVal)}</strong></span>
          </div>
          ${ev.comment ? `<div>${escapeHtml(ev.comment)}</div>` : "<div>Ek açıklama mevcut değil.</div>"}
        </div>
      </div>
    `;
  }

  list.innerHTML = html;
}

function renderAccountChips() {
  const cfg = state.config;
  if (!cfg) return;
  const enabled = cfg.x_accounts.filter((a) => a.enabled);
  const chips = [
    `<button class="acct-chip ${state.selectedAccountFilter === "ALL" ? "active" : ""}" data-handle="ALL">Tümü (${enabled.length})</button>`,
    ...enabled.map(
      (a) =>
        `<button class="acct-chip ${
          state.selectedAccountFilter.toLowerCase() === a.handle.toLowerCase() ? "active" : ""
        }" data-handle="${escapeHtml(a.handle)}">@${escapeHtml(a.handle)}</button>`
    ),
  ];
  $("accountChips").innerHTML = chips.join("");
}

function renderManagedAccounts() {
  const cfg = state.config;
  if (!cfg) return;
  if (cfg.x_accounts.length === 0) {
    $("managedAccountsList").innerHTML = `<div class="setting-hint">Henüz takip edilen hesap yok. Yukarıdan ekle.</div>`;
    return;
  }

  $("managedAccountsList").innerHTML = cfg.x_accounts
    .map(
      (a) => `
      <div class="managed-acct-item">
        <div class="managed-acct-left">
          <input type="checkbox" class="toggle acct-toggle" data-handle="${escapeHtml(a.handle)}" ${a.enabled ? "checked" : ""} />
          <span class="managed-acct-handle">@${escapeHtml(a.handle)}</span>
        </div>
        <button class="btn-xs danger acct-remove" data-handle="${escapeHtml(a.handle)}">Sil</button>
      </div>`
    )
    .join("");
}

function renderFeed() {
  const badge = $("xStatusBadge");
  const meta = $("xLastSync");
  const loginBtn = $("btnXLogin");

  if (state.feed.syncing) {
    badge.className = "status-badge syncing";
    badge.textContent = "Çekiliyor...";
  } else if (state.feed.logged_in) {
    badge.className = "status-badge online";
    badge.textContent = "X Bağlı";
  } else {
    badge.className = "status-badge offline";
    badge.textContent = "Giriş Gerekli";
  }

  loginBtn.style.display = state.feed.logged_in ? "none" : "inline-block";

  if (state.feed.updated_at) {
    const modeTag = state.feed.mode_used ? ` • ${state.feed.mode_used}` : "";
    meta.textContent = `Son: ${formatHm(Date.parse(state.feed.updated_at))}${modeTag}`;
  } else {
    meta.textContent = state.feed.logged_in ? "Hazır" : "Oturum bekleniyor";
  }

  const allTweets = state.feed.tweets || [];
  const filtered =
    state.selectedAccountFilter === "ALL"
      ? allTweets
      : allTweets.filter((t) => t.handle.toLowerCase() === state.selectedAccountFilter.toLowerCase());

  $("feedCount").textContent = String(allTweets.length);
  const list = $("feedList");

  let html = "";
  if (state.feed.error) {
    html += `<div class="error-banner">${escapeHtml(state.feed.error)}</div>`;
  }

  if (!state.feed.logged_in && filtered.length === 0) {
    html += `
      <div class="empty-state">
        <h3>Uygulama İçi X Oturumu</h3>
        <p>API anahtarı veya ücret ödemeden seçtiğin X hesaplarının gönderilerini doğrudan çekmek için X hesabına bir kez giriş yap.</p>
        <button class="btn-sm primary" id="btnEmptyXLogin">X Hesabına Giriş Yap</button>
      </div>
    `;
    list.innerHTML = html;
    $("btnEmptyXLogin")?.addEventListener("click", () => invoke("open_x_login"));
    return;
  }

  if (filtered.length === 0) {
    html += `
      <div class="empty-state">
        <h3>${state.feed.syncing ? "X gönderileri çekiliyor..." : "Henüz gönderi yok"}</h3>
        <p>${
          state.feed.syncing
            ? "Arka planda seçtiğin hesapların son gönderileri taranıyor."
            : "Yukarıdan Yenile'ye basabilir veya Ayarlar'dan Profil Tarama modunu deneyebilirsin."
        }</p>
      </div>
    `;
    list.innerHTML = html;
    return;
  }

  for (const t of filtered) {
    const initial = (t.display_name || t.handle || "X").charAt(0).toUpperCase();
    const avatarHtml = t.avatar_url
      ? `<img class="tweet-avatar" src="${escapeHtml(t.avatar_url)}" alt="" loading="lazy" />`
      : `<div class="tweet-avatar-fallback">${escapeHtml(initial)}</div>`;

    const mediaHtml =
      t.media_urls && t.media_urls.length > 0
        ? `<div class="tweet-media">${t.media_urls
            .slice(0, 2)
            .map((u) => `<img src="${escapeHtml(u)}" alt="" loading="lazy" data-open-url="${escapeHtml(t.url)}" />`)
            .join("")}</div>`
        : "";

    const quoteHtml =
      t.quote_text
        ? `<div class="tweet-quote"><strong>${escapeHtml(t.quote_author || "Alıntı")}</strong>${escapeHtml(t.quote_text)}</div>`
        : "";

    html += `
      <article class="tweet-card">
        ${t.social_context ? `<div class="tweet-social-ctx">↻ ${escapeHtml(t.social_context)}</div>` : ""}
        <div class="tweet-head">
          ${avatarHtml}
          <div class="tweet-body-col">
            <div class="tweet-author-row">
              <div class="tweet-author-left">
                <span class="tweet-name">${escapeHtml(t.display_name || t.handle)}</span>
                <span class="tweet-handle">@${escapeHtml(t.handle)}</span>
              </div>
              <span class="tweet-time" title="${escapeHtml(t.timestamp)}">${escapeHtml(formatRelativeTime(t.timestamp))}</span>
            </div>
            <div class="tweet-text">${highlightTweetText(t.text)}</div>
            ${quoteHtml}
            ${mediaHtml}
            <div class="tweet-footer">
              <div class="tweet-stats">
                ${t.replies ? `<span>💬 ${escapeHtml(t.replies)}</span>` : ""}
                ${t.reposts ? `<span>↻ ${escapeHtml(t.reposts)}</span>` : ""}
                ${t.likes ? `<span>♡ ${escapeHtml(t.likes)}</span>` : ""}
              </div>
              <button class="tweet-open-btn" data-open-url="${escapeHtml(t.url)}">X'te Aç ↗</button>
            </div>
          </div>
        </div>
      </article>
    `;
  }

  list.innerHTML = html;
}

function syncUiFromConfig() {
  const cfg = state.config;
  if (!cfg) return;

  // Pin button
  $("btnPin").classList.toggle("active", !!cfg.pinned);

  // Active tab
  const mode = cfg.active_tab || "calendar";
  $("contentArea").setAttribute("data-mode", mode);
  document.querySelectorAll(".tab-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.tab === mode);
  });

  // Date range
  document.querySelectorAll("#dateRangeGroup .seg-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.range === cfg.date_range);
  });

  // Impacts
  document.querySelectorAll("#impactGroup .impact-chip").forEach((btn) => {
    btn.classList.toggle("active", cfg.impacts.includes(btn.dataset.impact));
  });

  // Settings form
  $("selXMode").value = cfg.x_fetch_mode || "combined";
  $("selXInterval").value = String(cfg.x_refresh_secs || 90);
  $("chkNotifyEnabled").checked = !!cfg.notify_enabled;
  $("selNotifyMins").value = String(cfg.notify_minutes_before || 15);
  $("chkNotifyMedium").checked = cfg.notify_impacts.includes("medium");

  renderCurrencyStrip();
  renderAccountChips();
  renderManagedAccounts();
  renderCalendar();
  updateNextHighImpactBanner();
}

async function saveConfigPartial(mutator) {
  if (!state.config) return;
  mutator(state.config);
  state.config = await invoke("update_config", { newConfig: state.config });
  syncUiFromConfig();
}

async function addHandle(rawHandle) {
  const clean = (rawHandle || "").trim();
  if (!clean) return;
  try {
    state.config = await invoke("add_x_account", { handle: clean });
    syncUiFromConfig();
    if (state.feed.logged_in) {
      invoke("refresh_x_feed");
    }
  } catch (err) {
    alert(String(err));
  }
}

function bindEvents() {
  // Tabs
  document.querySelectorAll(".tab-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = btn.dataset.tab;
      saveConfigPartial((c) => {
        c.active_tab = tab;
      });
    });
  });

  // Date range
  document.querySelectorAll("#dateRangeGroup .seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      saveConfigPartial((c) => {
        c.date_range = btn.dataset.range;
      });
    });
  });

  // Impact toggles
  document.querySelectorAll("#impactGroup .impact-chip").forEach((btn) => {
    btn.addEventListener("click", () => {
      const imp = btn.dataset.impact;
      saveConfigPartial((c) => {
        if (c.impacts.includes(imp)) {
          if (c.impacts.length > 1) c.impacts = c.impacts.filter((x) => x !== imp);
        } else {
          c.impacts.push(imp);
        }
      });
    });
  });

  // Currency strip delegation
  $("currencyStrip").addEventListener("click", (e) => {
    const btn = e.target.closest(".cur-chip");
    if (!btn) return;
    const cur = btn.dataset.cur;
    saveConfigPartial((c) => {
      if (cur === "ALL") {
        c.currencies = [...ALL_CURRENCIES];
      } else if (c.currencies.includes(cur)) {
        if (c.currencies.length > 1) c.currencies = c.currencies.filter((x) => x !== cur);
      } else {
        c.currencies.push(cur);
      }
    });
  });

  // Event row expand
  $("calendarList").addEventListener("click", (e) => {
    const row = e.target.closest(".event-row");
    if (!row) return;
    const id = row.dataset.evId;
    if (state.expandedEventIds.has(id)) {
      state.expandedEventIds.delete(id);
      row.classList.remove("expanded");
    } else {
      state.expandedEventIds.add(id);
      row.classList.add("expanded");
    }
  });

  // Account filter chips
  $("accountChips").addEventListener("click", (e) => {
    const chip = e.target.closest(".acct-chip");
    if (!chip) return;
    state.selectedAccountFilter = chip.dataset.handle;
    renderAccountChips();
    renderFeed();
  });

  // Quick add account
  $("quickAddAccountForm").addEventListener("submit", async (e) => {
    e.preventDefault();
    const input = $("quickHandleInput");
    await addHandle(input.value);
    input.value = "";
  });

  // Settings add account
  $("settingsAddAccountForm").addEventListener("submit", async (e) => {
    e.preventDefault();
    const input = $("settingsHandleInput");
    await addHandle(input.value);
    input.value = "";
  });

  // Managed accounts toggle / delete
  $("managedAccountsList").addEventListener("click", async (e) => {
    const delBtn = e.target.closest(".acct-remove");
    if (delBtn) {
      const handle = delBtn.dataset.handle;
      state.config = await invoke("remove_x_account", { handle });
      if (state.selectedAccountFilter.toLowerCase() === handle.toLowerCase()) {
        state.selectedAccountFilter = "ALL";
      }
      syncUiFromConfig();
      renderFeed();
      return;
    }
    const chk = e.target.closest(".acct-toggle");
    if (chk) {
      const handle = chk.dataset.handle;
      state.config = await invoke("toggle_x_account", { handle, enabled: chk.checked });
      syncUiFromConfig();
    }
  });

  // Open tweet URL externally via Rust command
  $("feedList").addEventListener("click", (e) => {
    const trigger = e.target.closest("[data-open-url]");
    if (!trigger) return;
    const url = trigger.dataset.openUrl;
    if (url) invoke("open_external_url", { url });
  });

  // Topbar actions
  $("btnRefresh").addEventListener("click", async () => {
    $("btnRefresh").classList.add("spinning");
    try {
      await invoke("refresh_all");
    } finally {
      setTimeout(() => $("btnRefresh").classList.remove("spinning"), 600);
    }
  });

  $("btnPin").addEventListener("click", async () => {
    const newPinned = await invoke("toggle_pin");
    if (state.config) {
      state.config.pinned = newPinned;
      $("btnPin").classList.toggle("active", newPinned);
    }
  });

  $("btnSettings").addEventListener("click", () => {
    $("settingsDrawer").classList.toggle("hidden");
  });

  $("btnCloseSettings").addEventListener("click", () => {
    $("settingsDrawer").classList.add("hidden");
  });

  $("btnHide").addEventListener("click", () => {
    invoke("hide_popup");
  });

  // X Auth buttons
  $("btnXLogin").addEventListener("click", () => invoke("open_x_login"));
  $("btnSettingsXLogin").addEventListener("click", () => invoke("open_x_login"));
  $("btnSettingsXLogout").addEventListener("click", async () => {
    await invoke("logout_x");
  });
  $("btnXRefresh").addEventListener("click", () => invoke("refresh_x_feed"));

  // Settings controls
  $("selXMode").addEventListener("change", (e) => {
    saveConfigPartial((c) => {
      c.x_fetch_mode = e.target.value;
    });
  });

  $("selXInterval").addEventListener("change", (e) => {
    saveConfigPartial((c) => {
      c.x_refresh_secs = Number(e.target.value);
    });
  });

  $("chkNotifyEnabled").addEventListener("change", (e) => {
    saveConfigPartial((c) => {
      c.notify_enabled = e.target.checked;
    });
  });

  $("selNotifyMins").addEventListener("change", (e) => {
    saveConfigPartial((c) => {
      c.notify_minutes_before = Number(e.target.value);
    });
  });

  $("chkNotifyMedium").addEventListener("change", (e) => {
    saveConfigPartial((c) => {
      c.notify_impacts = e.target.checked ? ["high", "medium"] : ["high"];
    });
  });

  $("btnTestNotify").addEventListener("click", async () => {
    try {
      await invoke("test_notification");
    } catch (err) {
      alert("Bildirim hatası: " + err);
    }
  });

  $("btnDockCorner").addEventListener("click", () => {
    invoke("dock_popup");
  });

  // Escape key hides popup (or closes settings)
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      if (!$("settingsDrawer").classList.contains("hidden")) {
        $("settingsDrawer").classList.add("hidden");
      } else {
        invoke("hide_popup");
      }
    }
  });
}

async function init() {
  bindEvents();

  // Live 1-second ticker for clock & high-impact countdown
  const tick = () => {
    $("liveClock").textContent = formatClock(new Date());
    updateNextHighImpactBanner();
  };
  tick();
  setInterval(tick, 1000);
  // Refresh relative timestamps every 30s
  setInterval(() => {
    renderCalendar();
    renderFeed();
  }, 30000);

  // Listen to Rust backend events
  await listen("calendar-updated", (event) => {
    state.calendar = event.payload;
    renderCalendar();
    updateNextHighImpactBanner();
  });

  await listen("feed-updated", (event) => {
    state.feed = event.payload;
    renderFeed();
  });

  await listen("config-updated", async () => {
    state.config = await invoke("get_config");
    syncUiFromConfig();
  });

  // Load initial state from Rust backend
  const initial = await invoke("get_initial_state");
  state.config = initial.config;
  state.calendar = initial.calendar;
  state.feed = initial.feed;
  syncUiFromConfig();
  renderFeed();
}

init();
