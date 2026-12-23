const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const ALL_CURRENCIES = ["USD", "EUR", "GBP", "TRY", "JPY", "AUD", "CAD", "CHF", "CNY", "NZD"];
const ALL_IMPACTS = ["high", "medium", "low", "holiday"];
const IMPACT_LABELS = { high: "High impact", medium: "Medium impact", low: "Low impact", holiday: "Holiday" };
const DAY_MS = 86400000;
const GROUP_LIMIT = 8; // Events shown per country and time before "more"

const state = {
  config: null,
  calendar: { events: [], provider: "", updated_at: "", error: null },
  feed: { tweets: [], updated_at: "", logged_in: false, syncing: false, error: null },
  earnings: { reports: [], updated_at: "", error: null, loading: false },
  earningsView: "upcoming",
  accountFilter: "ALL",
  expanded: new Set(),
  openGroups: new Set(),
};

const $ = (id) => document.getElementById(id);

function escapeHtml(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/* ---------- Time ---------- */

function formatHm(ts) {
  return new Date(ts).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
}

function startOfDay(offset = 0) {
  const now = new Date();
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() + offset).getTime();
}

function dayName(ts) {
  if (ts >= startOfDay(-1) && ts < startOfDay()) return "Yesterday";
  if (ts >= startOfDay() && ts < startOfDay(1)) return "Today";
  if (ts >= startOfDay(1) && ts < startOfDay(2)) return "Tomorrow";
  return "";
}

function formatDay(ts) {
  const date = new Date(ts).toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" });
  const name = dayName(ts);
  return name ? `${name}, ${date}` : date;
}

function formatDuration(ms, withSeconds = false) {
  const secs = Math.max(0, Math.floor(ms / 1000));
  const days = Math.floor(secs / 86400);
  const hours = Math.floor((secs % 86400) / 3600);
  const mins = Math.floor((secs % 3600) / 60);
  if (days) return hours ? `${days}d ${hours}h` : `${days}d`;
  if (hours) return mins ? `${hours}h ${mins}m` : `${hours}h`;
  if (withSeconds && mins < 10) return mins ? `${mins}m ${secs % 60}s` : `${secs}s`;
  return mins ? `${mins}m` : "<1m";
}

function formatAgo(iso) {
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return "";
  const ms = Date.now() - ts;
  if (ms < 60000) return "now";
  const hours = Math.floor(ms / 3600000);
  if (hours >= 24) return `${Math.floor(hours / 24)}d ago`;
  return hours ? `${hours}h ago` : `${Math.floor(ms / 60000)}m ago`;
}

/* ---------- Helpers ---------- */

let toastTimer;
function showToast(message) {
  $("toast").textContent = message;
  $("toast").hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { $("toast").hidden = true; }, 5000);
}

async function call(command, args) {
  try {
    return await invoke(command, args);
  } catch (err) {
    showToast(String(err));
    return undefined;
  }
}

// Skips identical updates so periodic refreshes do not drop focus or text selection.
const lastHtml = new Map();
function setHtml(el, html) {
  if (lastHtml.get(el) === html) return;
  lastHtml.set(el, html);
  const focusedId = el.contains(document.activeElement) ? document.activeElement.dataset.evId : null;
  const top = el.scrollTop;
  el.innerHTML = html;
  el.scrollTop = top;
  if (focusedId) el.querySelector(`[data-ev-id="${CSS.escape(focusedId)}"]`)?.focus({ preventScroll: true });
}

/* ---------- Calendar ---------- */

// An empty list means "everything" in the saved config.
const selectedCurrencies = () => (state.config.currencies.length ? state.config.currencies : ALL_CURRENCIES);
const selectedImpacts = () => (state.config.impacts.length ? state.config.impacts : ALL_IMPACTS);
const allCurrenciesSelected = () => ALL_CURRENCIES.every((c) => selectedCurrencies().includes(c));
const allImpactsSelected = () => ALL_IMPACTS.every((i) => selectedImpacts().includes(i));

function visibleEvents() {
  const { currencies, impacts, date_range: range } = state.config;
  const now = Date.now();
  const daysSinceMonday = (new Date().getDay() + 6) % 7;
  // ForexFactory publishes the new week on Sunday, so Sunday looks ahead.
  const weekStart = daysSinceMonday === 6 ? 0 : -daysSinceMonday;
  let from = startOfDay(weekStart);
  let to = startOfDay(weekStart + (daysSinceMonday === 6 ? 8 : 7));
  if (range === "today") [from, to] = [startOfDay(), startOfDay(1)];
  if (range === "tomorrow") [from, to] = [startOfDay(1), startOfDay(2)];
  if (range === "upcoming") [from, to] = [now - 3 * 3600000, now + 2 * DAY_MS];

  return state.calendar.events.filter(
    (ev) =>
      ev.timestamp_ms >= from &&
      ev.timestamp_ms < to &&
      (!currencies.length || currencies.includes(ev.currency)) &&
      (!impacts.length || impacts.includes(ev.impact))
  );
}

function renderNextEvent() {
  if (!state.config) return;
  const now = Date.now();
  const { currencies } = state.config;
  const next = state.calendar.events
    .filter((ev) => ev.impact === "high" && ev.timestamp_ms > now)
    .filter((ev) => !currencies.length || currencies.includes(ev.currency))
    .sort((a, b) => a.timestamp_ms - b.timestamp_ms)[0];

  $("nextEvent").hidden = !next;
  if (!next) return;
  const left = next.timestamp_ms - now;
  const day = dayName(next.timestamp_ms) || new Date(next.timestamp_ms).toLocaleDateString("en-GB", { weekday: "long" });
  $("nextEventTitle").textContent = next.title;
  $("nextEventTitle").title = next.title;
  setHtml(
    $("nextEventMeta"),
    `${flagHtml(next.country)}<span>${escapeHtml(countryName(next.country))} · ${escapeHtml(day)} ${formatHm(next.timestamp_ms)}</span>`
  );
  $("nextEventCountdown").textContent = formatDuration(left, true);
  $("nextEvent").classList.toggle("soon", left <= 30 * 60000);
}

function calendarNotice() {
  const { error } = state.calendar;
  return error ? `<div class="notice">${escapeHtml(error)}</div>` : "";
}

function eventDetail(ev) {
  const lines = [IMPACT_LABELS[ev.impact] || ""];
  if (ev.actual_status === "better") lines.push("Better than forecast");
  if (ev.actual_status === "worse") lines.push("Worse than forecast");
  if (ev.actual_status === "inline") lines.push("In line with forecast");
  if (ev.period) lines.push(`Period: ${ev.period}`);
  if (ev.source) lines.push(`Source: ${ev.source}`);
  const comment = ev.comment ? `<p>${escapeHtml(ev.comment)}</p>` : "";
  return `<div class="event-detail"><p>${escapeHtml(lines.filter(Boolean).join(" · "))}</p>${comment}</div>`;
}

function renderEvent(ev) {
  const open = state.expanded.has(ev.id);
  const impact = IMPACT_LABELS[ev.impact] ? ev.impact : "low";
  const status = ["better", "worse"].includes(ev.actual_status) ? ev.actual_status : "";
  // Speeches and holidays have no figures, so their titles use the full width.
  const hasValues = ev.actual || ev.forecast || ev.previous;
  const values = hasValues
    ? `<span class="value actual ${status}">${escapeHtml(ev.actual)}</span>
      <span class="value">${escapeHtml(ev.forecast)}</span>
      <span class="value">${escapeHtml(ev.previous)}</span>`
    : "";

  return `
    <button class="event ${impact} ${hasValues ? "" : "no-values"}" data-ev-id="${escapeHtml(ev.id)}" aria-expanded="${open}">
      <i class="dot ${impact}" role="img" aria-label="${IMPACT_LABELS[impact]}" title="${IMPACT_LABELS[impact]}"></i>
      <span class="event-title">${escapeHtml(ev.title)}</span>
      ${values}
    </button>${open ? eventDetail(ev) : ""}`;
}

// One group per release time and country, most important events first.
function groupEvents(events) {
  const rank = (ev) => (ALL_IMPACTS.includes(ev.impact) ? ALL_IMPACTS.indexOf(ev.impact) : ALL_IMPACTS.length);
  const groups = new Map();
  for (const ev of events) {
    const key = `${ev.timestamp_ms}-${ev.country}-${ev.currency}`;
    if (!groups.has(key)) groups.set(key, { key, ts: ev.timestamp_ms, country: ev.country, currency: ev.currency, events: [] });
    groups.get(key).events.push(ev);
  }
  const list = [...groups.values()];
  list.forEach((g) => g.events.sort((a, b) => rank(a) - rank(b)));
  return list.sort((a, b) => a.ts - b.ts || rank(a.events[0]) - rank(b.events[0]));
}

function renderGroup(group, now) {
  const open = state.openGroups.has(group.key);
  const highCount = group.events.filter((ev) => ev.impact === "high").length;
  const limit = Math.max(GROUP_LIMIT, highCount); // Never hide an important event
  const hidden = group.events.length - limit;
  const shown = open ? group.events : group.events.slice(0, limit);
  const left = group.ts - now;
  const allDay = group.events.every((ev) => ev.impact === "holiday");
  const more =
    hidden > 0
      ? `<button class="more link" data-group="${escapeHtml(group.key)}" data-ev-id="${escapeHtml(group.key)}" aria-expanded="${open}">${open ? "Show less" : `${hidden} more`}</button>`
      : "";
  return `
    <section class="group ${left < 0 ? "past" : ""}">
      <div class="group-head">
        <span class="group-time">${allDay ? "All day" : formatHm(group.ts)}</span>
        ${flagHtml(group.country)}
        <span class="group-country">${escapeHtml(countryName(group.country))}</span>
        <span class="muted">${escapeHtml(group.currency)}</span>
        <small class="group-left">${!allDay && left > 0 && left < DAY_MS ? formatDuration(left) : ""}</small>
      </div>
      ${shown.map(renderEvent).join("")}
      ${more}
    </section>`;
}

function renderCalendar() {
  if (!state.config) return;
  const events = visibleEvents();
  const { updated_at, provider } = state.calendar;
  let html = calendarNotice();

  if (!events.length) {
    if (!updated_at && !state.calendar.error) {
      html += `<div class="empty">Loading calendar…</div>`;
    } else {
      const canWiden = state.config.date_range !== "week";
      html += `<div class="empty"><h3>No events</h3>
        <p>Nothing matches the selected day and filters.</p>
        ${canWiden ? `<button class="btn" data-show-week>Show this week</button>` : ""}</div>`;
    }
    setHtml($("calendarList"), html);
    return;
  }

  const now = Date.now();
  let lastDay = "";
  let nowShown = events[0].timestamp_ms >= now; // No marker when nothing is above it
  for (const group of groupEvents(events)) {
    const day = new Date(group.ts).toDateString();
    if (!nowShown && group.ts >= now) {
      html += `<div class="now">Now</div>`;
      nowShown = true;
    }
    if (day !== lastDay) {
      html += `<div class="day"><span>${escapeHtml(formatDay(group.ts))}</span><small>Actual</small><small>Forecast</small><small>Previous</small></div>`;
      lastDay = day;
    }
    html += renderGroup(group, now);
  }
  if (updated_at) {
    html += `<div class="list-foot">${escapeHtml(provider)} · Updated ${formatHm(Date.parse(updated_at))}</div>`;
  }
  setHtml($("calendarList"), html);
}

function scrollToNow() {
  const list = $("calendarList");
  const marker = list.querySelector(".now");
  if (!marker) {
    list.scrollTop = 0;
    return;
  }
  // Start at the last released group, clear of the sticky day header.
  const first = [...list.querySelectorAll(".group.past")].at(-1);
  const header = list.querySelector(".day");
  list.scrollTop = first.offsetTop - list.offsetTop - header.offsetHeight;
}

function renderFilters() {
  const cfg = state.config;
  document.querySelectorAll("#dateRangeGroup button").forEach((btn) => {
    const active = btn.dataset.range === cfg.date_range;
    btn.classList.toggle("active", active);
    btn.setAttribute("aria-pressed", active);
  });
  document.querySelectorAll("#impactGroup .chip").forEach((btn) => {
    btn.setAttribute("aria-pressed", selectedImpacts().includes(btn.dataset.impact));
  });

  const all = allCurrenciesSelected();
  setHtml(
    $("currencyGroup"),
    `<button class="chip" data-cur="ALL" aria-pressed="${all}">All</button>` +
      ALL_CURRENCIES.map(
        (c) => `<button class="chip" data-cur="${c}" aria-pressed="${!all && selectedCurrencies().includes(c)}" title="${countryName(c)}">${flagHtml(c)}${c}</button>`
      ).join("")
  );

  const active = (all ? 0 : 1) + (allImpactsSelected() ? 0 : 1);
  $("btnFilter").textContent = active ? `Filter (${active})` : "Filter";
}

/* ---------- Earnings ---------- */

const EARNINGS_REFRESH_MS = 5 * 60000;
const SESSIONS = { before: "Before US market opens", after: "After US market closes", unknown: "Time not announced" };

// Reports belong to the US trading day, whatever the local time zone is.
const usDay = (ts) => new Date(ts).toLocaleDateString("en-CA", { timeZone: "America/New_York" });

function formatUsDay(day) {
  const label = new Date(`${day}T12:00:00Z`).toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short", timeZone: "UTC" });
  const days = Math.round((Date.parse(day) - Date.parse(usDay(Date.now()))) / DAY_MS);
  const names = { "-1": "Yesterday", 0: "Today", 1: "Tomorrow" };
  return { label, distance: names[days] ?? (days > 0 ? `in ${days} days` : `${-days} days ago`) };
}

function formatMoney(value, compact) {
  if (value == null) return "";
  const digits = compact
    ? new Intl.NumberFormat("en-US", { notation: "compact", maximumSignificantDigits: 3 }).format(Math.abs(value))
    : Math.abs(value).toFixed(2);
  return `${value < 0 ? "-" : ""}$${digits}`;
}

function surprisePercent(actual, forecast) {
  if (actual == null || !forecast) return null;
  return ((actual - forecast) / Math.abs(forecast)) * 100;
}

// Differences that round to 0.0% count as meeting expectations.
const surpriseSign = (pct) => (pct == null || Math.abs(pct) < 0.05 ? 0 : Math.sign(pct));
const SURPRISE_TONE = { 1: "better", 0: "", "-1": "worse" };

function verdict(eps, revenue) {
  if (eps == null && revenue == null) return "";
  const signs = [surpriseSign(eps), surpriseSign(revenue)];
  const beat = signs.includes(1);
  const missed = signs.includes(-1);
  if (beat && missed) return `<span class="verdict">Mixed</span>`;
  if (beat) return `<span class="verdict better">Beat expectations</span>`;
  if (missed) return `<span class="verdict worse">Missed expectations</span>`;
  return `<span class="verdict">As expected</span>`;
}

function renderFigure(label, actual, forecast, pct, compact) {
  if (actual == null) return "";
  const change = pct == null ? "" : Math.abs(pct) >= 1000 ? `${pct > 0 ? ">" : "<-"}999%` : `${pct > 0 ? "+" : ""}${pct.toFixed(1)}%`;
  return `
    <div class="figure">
      <span class="muted">${label}</span>
      <b>${formatMoney(actual, compact)}</b>
      <span class="muted">${forecast == null ? "" : `expected ${formatMoney(forecast, compact)}`}</span>
      <span class="${SURPRISE_TONE[surpriseSign(pct)]}">${change}</span>
    </div>`;
}

function renderReport(r) {
  const name = `<span class="report-name"><b>${escapeHtml(r.ticker)}</b> <span class="muted">${escapeHtml(r.company)}</span></span>`;
  if (!r.reported) {
    const expected = [
      r.eps_forecast != null && `profit per share ${formatMoney(r.eps_forecast, false)}`,
      r.revenue_forecast != null && `revenue ${formatMoney(r.revenue_forecast, true)}`,
    ].filter(Boolean);
    return `
      <div class="report">
        <div class="report-head">${name}<small>${SESSIONS[r.session]}</small></div>
        ${expected.length ? `<small>Expected: ${expected.join(", ")}</small>` : ""}
      </div>`;
  }
  const eps = surprisePercent(r.eps_actual, r.eps_forecast);
  const revenue = surprisePercent(r.revenue_actual, r.revenue_forecast);
  return `
    <div class="report">
      <div class="report-head">${name}${verdict(eps, revenue)}</div>
      ${renderFigure("Profit per share", r.eps_actual, r.eps_forecast, eps, false)}
      ${renderFigure("Revenue", r.revenue_actual, r.revenue_forecast, revenue, true)}
    </div>`;
}

function visibleReports() {
  const today = usDay(Date.now());
  const results = state.earningsView === "results";
  const order = Object.keys(SESSIONS);
  return state.earnings.reports
    .map((r) => ({ ...r, day: usDay(r.timestamp_ms) }))
    .filter((r) => (results ? r.reported : !r.reported && r.day >= today))
    .sort(
      (a, b) =>
        (results ? -1 : 1) * a.day.localeCompare(b.day) || // Newest results first
        order.indexOf(a.session) - order.indexOf(b.session) ||
        b.dollar_volume - a.dollar_volume
    );
}

function renderEarnings() {
  document.querySelectorAll("#earningsView button").forEach((btn) => {
    const active = btn.dataset.view === state.earningsView;
    btn.classList.toggle("active", active);
    btn.setAttribute("aria-pressed", active);
  });

  const { error, loading, updated_at } = state.earnings;
  let html = error ? `<div class="notice">${escapeHtml(error)}</div>` : "";
  const reports = visibleReports();
  if (!reports.length) {
    if (loading && !updated_at) html += `<div class="empty">Loading earnings…</div>`;
    else if (updated_at) html += `<div class="empty"><h3>No earnings</h3><p>Nothing to show here right now.</p></div>`;
    setHtml($("earningsList"), html);
    return;
  }

  let day = "";
  for (const r of reports) {
    if (r.day !== day) {
      day = r.day;
      const { label, distance } = formatUsDay(day);
      html += `<div class="day earnings-day"><span>${label}</span><small>${distance}</small></div>`;
    }
    html += renderReport(r);
  }
  html += `<div class="list-foot">TradingView · Updated ${formatHm(Date.parse(updated_at))}</div>`;
  setHtml($("earningsList"), html);
}

async function loadEarnings(force = false) {
  const age = Date.now() - (Date.parse(state.earnings.updated_at) || 0);
  if (state.earnings.loading || (!force && age < EARNINGS_REFRESH_MS)) return;
  state.earnings.loading = true;
  renderEarnings();
  try {
    state.earnings = { ...(await invoke("get_earnings")), error: null, loading: false };
  } catch (err) {
    state.earnings = { ...state.earnings, error: String(err), loading: false };
  }
  renderEarnings();
}

/* ---------- X feed ---------- */

const enabledAccounts = () => state.config.x_accounts.filter((a) => a.enabled);

function renderAccountFilter() {
  const accounts = enabledAccounts();
  if (!accounts.some((a) => a.handle === state.accountFilter)) state.accountFilter = "ALL";
  setHtml(
    $("accountFilter"),
    `<option value="ALL">All accounts</option>` +
      accounts.map((a) => `<option value="${escapeHtml(a.handle)}">@${escapeHtml(a.handle)}</option>`).join("")
  );
  $("accountFilter").value = state.accountFilter;
}

function renderPost(t) {
  const name = t.display_name || t.handle;
  const avatar = t.avatar_url
    ? `<img class="avatar" src="${escapeHtml(t.avatar_url)}" alt="" loading="lazy" />`
    : `<div class="avatar">${escapeHtml(name.charAt(0).toUpperCase())}</div>`;
  const quote = t.quote_text
    ? `<div class="post-quote">${t.quote_author ? `${escapeHtml(t.quote_author)}: ` : ""}${escapeHtml(t.quote_text)}</div>`
    : "";
  const media = (t.media_urls || [])
    .slice(0, 2)
    .map((u) => `<img src="${escapeHtml(u)}" alt="Post image" loading="lazy" data-open-url="${escapeHtml(t.url)}" />`)
    .join("");
  return `
    <article class="post">
      ${avatar}
      <div class="post-body">
        ${t.social_context ? `<small>${escapeHtml(t.social_context)}</small>` : ""}
        <div class="post-head">
          <span class="post-name" title="@${escapeHtml(t.handle)}">${escapeHtml(name)}</span>
          <span class="post-time">${formatAgo(t.timestamp)}</span>
        </div>
        <div class="post-text">${escapeHtml(t.text)}</div>
        ${quote}
        ${media ? `<div class="post-media">${media}</div>` : ""}
        <button class="link" data-open-url="${escapeHtml(t.url)}">${t.url.startsWith("https://x.com/") ? "Open on X" : "Read more"}</button>
      </div>
    </article>`;
}

function renderFeed() {
  if (!state.config) return;
  const { tweets, logged_in, syncing, updated_at, error } = state.feed;
  const posts =
    state.accountFilter === "ALL"
      ? tweets
      : tweets.filter((t) => t.handle.toLowerCase() === state.accountFilter.toLowerCase());

  $("feedStatus").textContent = syncing
    ? "Refreshing…"
    : logged_in && updated_at
      ? `Updated ${formatHm(Date.parse(updated_at))}`
      : "";
  $("xSessionText").textContent = logged_in ? "Logged in to X" : "Not logged in to X";
  $("btnXSession").textContent = logged_in ? "Log out" : "Log in";

  const noAccounts = !enabledAccounts().length;
  let html = "";
  if (error && !noAccounts) html += `<div class="notice">${escapeHtml(error)}</div>`;

  if (!logged_in && !posts.length) {
    html += `<div class="empty"><h3>Log in to X</h3>
      <p>Posts from the accounts you follow here will appear in this list. You only need to log in once.</p>
      <button class="btn primary" data-login>Log in</button></div>`;
  } else if (noAccounts) {
    html += `<div class="empty"><h3>No accounts yet</h3>
      <p>Add the accounts whose posts you want to see.</p>
      <button class="btn primary" data-open-settings>Add account</button></div>`;
  } else if (!posts.length) {
    html += syncing
      ? `<div class="empty">Loading posts…</div>`
      : `<div class="empty"><h3>No posts</h3><p>The app will try again soon, or you can refresh now.</p></div>`;
  } else {
    if (!logged_in) {
      html += `<div class="notice"><span>You are logged out of X, so no new posts are loading.</span><button class="btn" data-login>Log in</button></div>`;
    }
    html += posts.map(renderPost).join("");
  }
  setHtml($("feedList"), html);
}

/* ---------- Settings ---------- */

function renderSettings() {
  const cfg = state.config;
  $("selXMode").value = cfg.x_fetch_mode;
  $("selXInterval").value = String(cfg.x_refresh_secs);
  $("chkNotifyEnabled").checked = cfg.notify_enabled;
  $("selNotifyMins").value = String(cfg.notify_minutes_before);
  $("chkNotifyMedium").checked = cfg.notify_impacts.includes("medium");
  $("chkNotifyRelease").checked = cfg.notify_release;
  $("selNotifyMins").disabled = !cfg.notify_enabled;
  $("chkNotifyMedium").disabled = !cfg.notify_enabled && !cfg.notify_release;

  // Always rebuilt: a checkbox click changes state that the HTML cache cannot see.
  $("managedAccountsList").innerHTML = cfg.x_accounts
    .map((a) => {
      const handle = escapeHtml(a.handle);
      return `<div class="row"><span>@${handle}</span><div class="account-actions">
        <button class="link" data-remove="${handle}" aria-label="Remove @${handle}">Remove</button>
        <input type="checkbox" class="switch" data-toggle="${handle}" aria-label="Show posts from @${handle}" ${a.enabled ? "checked" : ""} />
      </div></div>`;
    })
    .join("");
}

async function loadAutostart() {
  const enabled = await call("get_autostart");
  if (enabled !== undefined) $("chkAutostart").checked = enabled;
}

function openSettings(open) {
  if (open) loadAutostart();
  $("settingsDrawer").hidden = !open;
  (open ? $("btnCloseSettings") : $("btnSettings")).focus();
}

/* ---------- Config ---------- */

function renderPin() {
  $("btnPin").setAttribute("aria-pressed", state.config.pinned);
}

function renderAll() {
  if (!state.config) return;
  const mode = state.config.active_tab || "calendar";
  $("contentArea").dataset.mode = mode;
  document.querySelectorAll(".tab").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.tab === mode);
    btn.setAttribute("aria-pressed", btn.dataset.tab === mode);
  });
  renderPin();
  renderFilters();
  renderNextEvent();
  renderCalendar();
  renderEarnings();
  if (mode === "earnings") loadEarnings();
  renderAccountFilter();
  renderFeed();
  renderSettings();
}

function applyConfig(config) {
  if (config) state.config = config;
  renderAll();
}

async function saveConfig(changes) {
  if (!state.config) return;
  state.config = { ...state.config, ...changes };
  renderAll();
  await call("update_config", { newConfig: state.config });
}

/* ---------- Events ---------- */

function bindEvents() {
  document.querySelector(".tabs").addEventListener("click", (e) => {
    const tab = e.target.closest(".tab")?.dataset.tab;
    if (tab) saveConfig({ active_tab: tab });
  });

  $("dateRangeGroup").addEventListener("click", (e) => {
    const range = e.target.closest("button")?.dataset.range;
    if (!range) return;
    saveConfig({ date_range: range });
    scrollToNow();
  });

  $("btnFilter").addEventListener("click", () => {
    const panel = $("filterPanel");
    panel.hidden = !panel.hidden;
    $("btnFilter").setAttribute("aria-expanded", !panel.hidden);
  });

  $("impactGroup").addEventListener("click", (e) => {
    const impact = e.target.closest(".chip")?.dataset.impact;
    if (!impact) return;
    const current = selectedImpacts();
    const next = current.includes(impact) ? current.filter((i) => i !== impact) : [...current, impact];
    if (next.length) saveConfig({ impacts: next });
  });

  $("currencyGroup").addEventListener("click", (e) => {
    const cur = e.target.closest(".chip")?.dataset.cur;
    if (!cur) return;
    const current = allCurrenciesSelected() ? [] : selectedCurrencies();
    let next = current.includes(cur) ? current.filter((c) => c !== cur) : [...current, cur];
    if (cur === "ALL" || !next.length) next = [...ALL_CURRENCIES];
    saveConfig({ currencies: next });
  });

  $("calendarList").addEventListener("click", (e) => {
    if (e.target.closest("[data-show-week]")) {
      saveConfig({ date_range: "week" });
      scrollToNow();
      return;
    }
    const group = e.target.closest("[data-group]")?.dataset.group;
    if (group) {
      if (!state.openGroups.delete(group)) state.openGroups.add(group);
      renderCalendar();
      return;
    }
    const id = e.target.closest(".event")?.dataset.evId;
    if (!id) return;
    if (!state.expanded.delete(id)) state.expanded.add(id);
    renderCalendar();
  });

  $("earningsView").addEventListener("click", (e) => {
    const view = e.target.closest("button")?.dataset.view;
    if (!view) return;
    state.earningsView = view;
    renderEarnings();
    $("earningsList").scrollTop = 0;
  });

  $("accountFilter").addEventListener("change", (e) => {
    state.accountFilter = e.target.value;
    renderFeed();
    $("feedList").scrollTop = 0;
  });

  $("feedList").addEventListener("click", (e) => {
    if (e.target.closest("[data-login]")) return call("open_x_login");
    if (e.target.closest("[data-open-settings]")) return openSettings(true);
    const url = e.target.closest("[data-open-url]")?.dataset.openUrl;
    if (url) call("open_external_url", { url });
  });

  $("btnRefresh").addEventListener("click", async () => {
    const btn = $("btnRefresh");
    btn.classList.add("spinning");
    btn.disabled = true;
    const onEarnings = state.config?.active_tab === "earnings";
    await Promise.all([call("refresh_all"), onEarnings && loadEarnings(true)]);
    btn.classList.remove("spinning");
    btn.disabled = false;
  });

  $("btnPin").addEventListener("click", async () => {
    const pinned = await call("toggle_pin");
    if (pinned === undefined) return;
    state.config.pinned = pinned;
    renderPin();
  });

  $("btnSettings").addEventListener("click", () => openSettings(true));
  $("btnCloseSettings").addEventListener("click", () => openSettings(false));
  $("btnHide").addEventListener("click", () => call("hide_popup"));

  $("btnXSession").addEventListener("click", () => call(state.feed.logged_in ? "logout_x" : "open_x_login"));

  $("addAccountForm").addEventListener("submit", async (e) => {
    e.preventDefault();
    const handle = $("handleInput").value.trim();
    if (!handle) return;
    const config = await call("add_x_account", { handle });
    if (!config) return;
    $("handleInput").value = "";
    applyConfig(config);
    if (state.feed.logged_in) call("refresh_x_feed");
  });

  $("managedAccountsList").addEventListener("click", async (e) => {
    const handle = e.target.closest("[data-remove]")?.dataset.remove;
    if (handle) applyConfig(await call("remove_x_account", { handle }));
  });
  $("managedAccountsList").addEventListener("change", async (e) => {
    const handle = e.target.dataset.toggle;
    if (handle) applyConfig(await call("toggle_x_account", { handle, enabled: e.target.checked }));
  });

  $("selXMode").addEventListener("change", (e) => saveConfig({ x_fetch_mode: e.target.value }));
  $("selXInterval").addEventListener("change", (e) => saveConfig({ x_refresh_secs: Number(e.target.value) }));
  $("chkNotifyEnabled").addEventListener("change", (e) => saveConfig({ notify_enabled: e.target.checked }));
  $("selNotifyMins").addEventListener("change", (e) => saveConfig({ notify_minutes_before: Number(e.target.value) }));
  $("chkNotifyMedium").addEventListener("change", (e) =>
    saveConfig({ notify_impacts: e.target.checked ? ["high", "medium"] : ["high"] })
  );
  $("chkNotifyRelease").addEventListener("change", (e) => saveConfig({ notify_release: e.target.checked }));
  $("chkAutostart").addEventListener("change", async (e) => {
    await call("set_autostart", { enabled: e.target.checked });
    loadAutostart();
  });
  $("btnTestNotify").addEventListener("click", () => call("test_notification"));
  $("btnDockCorner").addEventListener("click", () => call("dock_popup"));

  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    if (!$("settingsDrawer").hidden) openSettings(false);
    else call("hide_popup");
  });
}

async function init() {
  bindEvents();

  await listen("calendar-updated", (event) => {
    state.calendar = event.payload;
    renderCalendar();
    renderNextEvent();
  });
  await listen("feed-updated", (event) => {
    state.feed = event.payload;
    renderFeed();
  });
  await listen("config-updated", async () => applyConfig(await call("get_config")));

  const initial = await call("get_initial_state");
  if (!initial) return;
  state.config = initial.config;
  state.calendar = initial.calendar;
  state.feed = initial.feed;
  renderAll();
  scrollToNow();

  setInterval(renderNextEvent, 1000);
  setInterval(() => {
    renderCalendar();
    renderFeed();
    if (state.config.active_tab === "earnings") loadEarnings();
  }, 30000);
}

init();
