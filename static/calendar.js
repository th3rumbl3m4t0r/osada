// The calendar (Round 44): month, week, day and agenda over the person's calendars at their mail
// server (web_cal.rs), the calendars others share with them beside; events with all they carry
// (repeats, a reminder, how the time shows to others: busy, tentative, free or not available,
// private, where, notes) and the people included, osada's of every OU or outside addresses, with
// their availability; answering invitations; one's status and working hours, and everyone's.

let h, modal, api, status, select, check, win, confirmModal;

const pad = n => String(n).padStart(2, '0');
const ymd = d => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const hm = d => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
const localIso = d => `${ymd(d)}T${hm(d)}:00`;
const dayStart = d => new Date(d.getFullYear(), d.getMonth(), d.getDate());
const addDays = (d, n) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n, d.getHours(), d.getMinutes());
const utcZ = d => new Date(d).toISOString().slice(0, 19) + 'Z';
const enc = encodeURIComponent;
const MYTZ = (Intl.DateTimeFormat().resolvedOptions().timeZone) || 'UTC';
const EMAIL = /^[^\s@<>",;]+@[^\s@<>",;]+\.[^\s@<>",;]+$/;
const LS = (k, v) => { try { if (v === undefined) return JSON.parse(localStorage.getItem(k)); localStorage.setItem(k, JSON.stringify(v)); } catch (e) { /* private mode */ } return null; };

const VIEWS = ['month', 'week', 'day', 'agenda'];
const SHOW = [['busy', 'busy'], ['tentative', 'tentative'], ['free', 'free'], ['unavailable', 'not available']];
const SHOW_LABEL = Object.fromEntries(SHOW);
const SET_STATUS = [['auto', 'automatic: my hours and calendar'], ['available', 'available'], ['busy', 'busy'], ['away', 'away'], ['unavailable', 'not available']];
const STATUS_LABEL = { available: 'available', busy: 'busy', tentative: 'maybe busy', away: 'away', unavailable: 'not available', off: 'off hours', unset: 'no status' };
const UNTIL = [['', 'until I change it'], ['1h', 'for an hour'], ['4h', 'for 4 hours'], ['today', 'until tonight'], ['week', 'until the end of the week']];
const ANSWER = { accepted: ['✓', 'accepted'], tentative: ['?', 'maybe'], declined: ['✗', 'declined'], 'needs-action': ['…', 'no answer yet'], delegated: ['→', 'delegated'] };
const WD = ['mo', 'tu', 'we', 'th', 'fr', 'sa', 'su'];
const WD_SHORT = { mo: 'Mo', tu: 'Tu', we: 'We', th: 'Th', fr: 'Fr', sa: 'Sa', su: 'Su' };
const WD_LONG = { mo: 'Monday', tu: 'Tuesday', we: 'Wednesday', th: 'Thursday', fr: 'Friday', sa: 'Saturday', su: 'Sunday' };
const REMIND = [['', 'no reminder'], ['0', 'when it starts'], ['5', '5 minutes before'], ['10', '10 minutes before'], ['15', '15 minutes before'], ['30', '30 minutes before'],
  ['60', '1 hour before'], ['120', '2 hours before'], ['1440', '1 day before'], ['2880', '2 days before'], ['10080', '1 week before']];
const REPEAT = [['', 'does not repeat'], ['daily', 'every day'], ['weekly', 'every week'], ['monthly', 'every month'], ['yearly', 'every year']];
const UNIT = { daily: 'day(s)', weekly: 'week(s)', monthly: 'month(s)', yearly: 'year(s)' };
const PALETTE = ['#4a90d9', '#e0823d', '#5cb85c', '#c55fc5', '#d9534f', '#2bb3a8', '#b8a632', '#7f7fd5'];
const HOUR_PX = 40;
const Q = 15 * 60e3;

// the page's state
const S = { view: 'week', day: null, data: null, events: [], upcoming: [], me: [], people: [], mine: null, busyNow: {}, prefs: { hidden: [], apart: [], colors: {} }, nowLines: [],
  root: null, bar: null, main: null, sStatus: null, sInv: null, sCals: null, sPeople: null, pq: null, plist: null, timer: 0, seq: 0 };

// ---- time ----

const fmts = {};
function tzParts(ms, tz) {
  const f = fmts[tz] || (fmts[tz] = new Intl.DateTimeFormat('en-US', { timeZone: tz, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit', weekday: 'short' }));
  const o = {};
  for (const p of f.formatToParts(new Date(ms))) o[p.type] = p.value;
  return o;
}
function tzOffset(ms, tz) {
  const o = tzParts(ms, tz);
  return Date.UTC(+o.year, +o.month - 1, +o.day, +o.hour % 24, +o.minute, +o.second) - Math.floor(ms / 1000) * 1000;
}
// a local date-time in a time zone (none: the browser's) → ms
function fromLocal(s, tz) {
  const m = /^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d)(?::(\d\d))?/.exec(s || '');
  if (!m) return NaN;
  const parts = [+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +(m[6] || 0)];
  if (!tz) return new Date(...parts).getTime();
  try {
    const guess = Date.UTC(...parts);
    let t = guess - tzOffset(guess, tz);
    t = guess - tzOffset(t, tz);
    return t;
  } catch (e) { return new Date(...parts).getTime(); }
}
function durMs(s) {
  const m = /^-?P(?:(\d+)W)?(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?)?$/.exec(s || '');
  if (!m) return 0;
  return ((+m[1] || 0) * 7 * 86400 + (+m[2] || 0) * 86400 + (+m[3] || 0) * 3600 + (+m[4] || 0) * 60 + (+m[5] || 0)) * 1000;
}
function durOf(ms) {
  let s = Math.max(0, Math.round(ms / 1000));
  const d = Math.floor(s / 86400); s %= 86400;
  const hh = Math.floor(s / 3600); s %= 3600;
  const mm = Math.floor(s / 60);
  let out = 'P' + (d ? `${d}D` : '');
  if (hh || mm) out += 'T' + (hh ? `${hh}H` : '') + (mm ? `${mm}M` : '');
  return out === 'P' ? 'PT0M' : out;
}
const WD_OF = { Mon: 'mo', Tue: 'tu', Wed: 'we', Thu: 'th', Fri: 'fr', Sat: 'sa', Sun: 'su' };
// whether `ms` is in someone's working hours ({tz, days})
function inHours(hours, ms) {
  if (!hours || !hours.days) return true;
  let o;
  try { o = tzParts(ms, hours.tz || MYTZ); } catch (e) { o = tzParts(ms, MYTZ); }
  const t = `${pad(+o.hour % 24)}:${o.minute}`;
  return (hours.days[WD_OF[o.weekday]] || []).some(([a, b]) => t >= a && t < b);
}
// the spans of [t0, t1) outside someone's working hours
function offSpans(hours, t0, t1) {
  const out = [];
  if (!hours || !hours.days) return out;
  let from = null;
  for (let t = t0; t < t1; t += Q) {
    const on = inHours(hours, t);
    if (!on && from === null) from = t;
    if (on && from !== null) { out.push([from, t]); from = null; }
  }
  if (from !== null) out.push([from, t1]);
  return out;
}
function hoursText(hours) {
  if (!hours || !hours.days) return 'no working hours set';
  const parts = [];
  let i = 0;
  while (i < 7) {
    const r = JSON.stringify(hours.days[WD[i]] || []);
    let j = i;
    while (j + 1 < 7 && JSON.stringify(hours.days[WD[j + 1]] || []) === r) j++;
    if (r !== '[]') parts.push(`${WD_SHORT[WD[i]]}${j > i ? '–' + WD_SHORT[WD[j]] : ''} ${(hours.days[WD[i]]).map(([a, b]) => `${a}–${b}`).join(', ')}`);
    i = j + 1;
  }
  return `${parts.join('; ') || 'none'} (${hours.tz})`;
}
// someone's busy times (availability): local start, its zone, a duration → [{t0, t1, show}]
function periods(p) {
  return ((p && p.busy) || []).map(b => {
    let t0, t1;
    if (b.all_day) {
      const [y, mo, d] = String(b.start || '').slice(0, 10).split('-').map(Number);
      t0 = new Date(y, mo - 1, d).getTime();
      t1 = new Date(y, mo - 1, d + Math.max(1, Math.round(durMs(b.duration) / 86400e3))).getTime();
    } else { t0 = fromLocal(b.start, b.tz); t1 = t0 + durMs(b.duration); }
    return { t0, t1, show: b.show };
  }).filter(b => !isNaN(b.t0));
}
const whenText = iso => { const d = new Date(iso); return ymd(d) === ymd(new Date()) ? hm(d) : d.toLocaleString([], { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }); };

// ---- status ----

// what shows of someone now: a status they set (until it ends), else what their calendar says
// now, else their working hours
function statusOf(presence, hours, busy) {
  const now = Date.now();
  const p = presence && (!presence.until || Date.parse(presence.until) > now) ? presence : null;
  const note = (p && p.note) || '';
  if (p && p.status && p.status !== 'auto') return { s: p.status, why: [note, p.until ? `until ${whenText(p.until)}` : ''].filter(Boolean).join(' · ') };
  if (busy) return { s: busy === 'unavailable' ? 'unavailable' : busy === 'tentative' ? 'tentative' : 'busy', why: note || 'in their calendar' };
  if (hours && hours.days) return inHours(hours, now) ? { s: 'available', why: note || 'working hours' } : { s: 'off', why: note };
  return { s: 'unset', why: note };
}
const dot = s => h('span', { class: `pdot ${s}`, title: STATUS_LABEL[s] || s });
function myStatus() {
  const mine = S.mine || {};
  const email = S.me[0] || '';
  const ev = S.upcoming.find(e => !e.shared && !e.all && e.show !== 'free' && e.myAnswer !== 'declined' && e.t0 <= Date.now() && e.t1 > Date.now());
  return statusOf(mine.presence, mine.hours, (ev && ev.show) || S.busyNow[email] || null);
}
function personStatus(p) {
  if (p.me) return myStatus();
  return statusOf(p.presence, p.hours, S.busyNow[(p.email || '').toLowerCase()] || null);
}
const ouLabel = ou => !ou || ou === '/' ? 'the organisation' : ou;

// ---- events ----

function showOf(e) {
  if (e.keywords && e.keywords['not available']) return 'unavailable';
  if (e.status === 'tentative') return 'tentative';
  if (e.freeBusyStatus === 'free') return 'free';
  return 'busy';
}
function norm(e, shared) {
  const me = S.me;
  const all = !!e.showWithoutTime;
  let t0, t1;
  if (all) {
    const [y, mo, d] = (e.start || '').slice(0, 10).split('-').map(Number);
    t0 = new Date(y, mo - 1, d).getTime();
    t1 = new Date(y, mo - 1, d + Math.max(1, Math.round(durMs(e.duration) / 86400e3))).getTime();
  } else {
    t0 = fromLocal(e.start, e.timeZone);
    t1 = t0 + durMs(e.duration);
  }
  const addr = s => String(s || '').replace(/^mailto:/i, '').toLowerCase();
  const people = Object.entries(e.participants || {}).map(([k, p]) => ({ key: k, name: p.name || '', email: addr(p.calendarAddress || (p.sendTo && p.sendTo.imip)),
    status: p.participationStatus || 'needs-action', owner: !!(p.roles && p.roles.owner) }));
  const org = addr(e.organizerCalendarAddress) || (people.find(p => p.owner) || {}).email || '';
  const iOrganize = !shared && (!people.length || !org || me.includes(org));
  const mine = people.find(p => me.includes(p.email));
  const alert = Object.values(e.alerts || {})[0];
  const off = alert && alert.trigger && alert.trigger.offset;
  return { ...e, series: e.baseEventId || e.id, repeats: !!(e.baseEventId && e.recurrenceId) || !!e.recurrenceRule, all, t0, t1,
    cal: (shared ? shared + '/' : '') + (Object.keys(e.calendarIds || {})[0] || ''), shared: shared || null, show: showOf(e), people, organizer: org, iOrganize,
    myAnswer: !iOrganize && mine ? mine.status : null, where: Object.values(e.locations || {}).map(l => l.name).filter(Boolean).join(', '),
    alertMin: off != null ? Math.round(durMs(off) / 60e3) : null };
}
function calendars() {
  const own = ((S.data && S.data.calendars) || []).map((c, i) => ({ ...c, key: c.id, color: c.color || PALETTE[i % PALETTE.length] }));
  const shared = ((S.data && S.data.shared) || []).flatMap((a, j) => (a.calendars || []).map((c, i) => ({ ...c, key: `${a.account}/${c.id}`, account: a.account, owner: a.name,
    color: S.prefs.colors[`${a.account}/${c.id}`] || c.color || PALETTE[(i + j + 3) % PALETTE.length],
    isVisible: !S.prefs.hidden.includes(`${a.account}/${c.id}`), apart: S.prefs.apart.includes(`${a.account}/${c.id}`) })));
  return { own, shared, all: [...own, ...shared] };
}
const calOf = key => calendars().all.find(c => c.key === key);
const colorOf = key => { const c = calOf(key); return (c && c.color) || 'var(--accent)'; };
const hidden = key => { const c = calOf(key); return !!c && c.isVisible === false; };
const apart = key => { const c = calOf(key); return !!c && !!c.apart; };
function onDay(list, d) {
  const a = d.getTime(), b = addDays(d, 1).getTime();
  return list.filter(e => !hidden(e.cal) && e.t0 < b && (e.t1 > a || (e.t1 === e.t0 && e.t0 >= a)))
    .sort((x, y) => (y.all - x.all) || x.t0 - y.t0 || (x.title || '').localeCompare(y.title || ''));
}
const timeText = e => e.all ? 'all day' : `${hm(new Date(e.t0))}–${hm(new Date(e.t1))}`;
const evClass = (base, e) => `${base} show-${e.show}${e.myAnswer === 'needs-action' ? ' ask' : ''}${e.myAnswer === 'declined' ? ' declined' : ''}${e.shared ? ' shared' : ''}`;
const tip = e => `${timeText(e)} ${e.title || '(no title)'}${e.where ? ' · ' + e.where : ''} · ${SHOW_LABEL[e.show]}`;

// ---- the page ----

export function calendarPage(ctx) {
  ({ h, modal, api, status, select, check, win, confirmModal } = ctx);
  S.view = VIEWS.includes(LS('osada.cal.view')) ? LS('osada.cal.view') : 'week';
  S.day = dayStart(new Date());
  S.bar = h('div', { class: 'cal-bar' });
  S.main = h('div', { class: 'cal-main', id: 'cal-main' });
  S.sStatus = h('div', { id: 'cal-status-box' });
  S.sInv = h('div', { id: 'cal-invites' });
  S.sCals = h('div', { id: 'cal-cals' });
  S.pq = h('input', { type: 'search', placeholder: 'find someone', id: 'cal-people-q', autocomplete: 'off', style: 'width:100%' });
  S.plist = h('div', { class: 'cal-plist', id: 'cal-people' }, h('p', { class: 'dim' }, 'loading…'));
  S.pq.addEventListener('input', drawPeople);
  S.sPeople = win('people and their status', S.pq, S.plist);
  S.root = h('div', { class: 'calendar' },
    h('section', { class: 'win cal-pane' }, h('div', { class: 'titlebar' }, 'calendar'), h('div', { class: 'body' }, S.bar, S.main)),
    h('div', { class: 'cal-side' }, S.sStatus, S.sInv, S.sCals, S.sPeople));
  ctx.$app.append(S.root);
  clearInterval(S.timer);
  let ticks = 0;
  S.timer = setInterval(() => {
    if (!document.body.contains(S.root)) { clearInterval(S.timer); return; }
    placeNow(); drawStatus(); drawPeople();
    if (++ticks % 5 === 0) loadBusyNow();
  }, 60e3);
  loadPrefs(); loadMine(); loadPeople(); load(); loadUpcoming();
}

// how the person has the page show calendars (Round 45): shared ones hidden, in a window of their
// own, a colour of their own; kept with their settings (this browser's, if they cannot be)
async function loadPrefs() {
  const local = LS('osada.cal.prefs');
  try {
    const r = await api('GET', '/api/pim/calview');
    const v = r.view || local || { hidden: LS('osada.cal.hidden') || [] };
    S.prefs = { hidden: v.hidden || [], apart: v.apart || [], colors: v.colors || {} };
  } catch (e) { if (local) S.prefs = { hidden: [], apart: [], colors: {}, ...local }; }
  if (S.data) { drawMain(); drawCals(); }
}
async function savePrefs() {
  LS('osada.cal.prefs', S.prefs);
  try { await api('POST', '/api/pim/calview', S.prefs); } catch (e) { status(`kept in this browser only: ${e.message}`, 'bad'); }
  drawMain(); drawCals();
}

// what is coming (90 days, whatever is shown): the invitations to answer, what the person is in now
async function loadUpcoming() {
  const d0 = dayStart(new Date());
  try {
    const d = await api('GET', `/api/pim/calendar?from=${enc(utcZ(addDays(d0, -1)))}&to=${enc(utcZ(addDays(d0, 90)))}`);
    S.me = d.me || S.me;
    S.upcoming = (d.events || []).map(x => norm(x, null));
  } catch (e) { S.upcoming = []; }
  drawInvites(); drawStatus(); drawPeople();
}
const reload = () => { load(); loadUpcoming(); };

async function loadMine() {
  try { S.mine = await api('GET', '/api/pim/presence'); } catch (e) { S.mine = { error: e.message }; }
  drawStatus(); drawPeople();
}
async function loadPeople() {
  try { S.people = (await api('GET', '/api/pim/people')).people || []; } catch (e) { S.plist.replaceChildren(h('p', { class: 'bad' }, e.message)); return; }
  S.people.sort((a, b) => (b.me - a.me) || a.display.localeCompare(b.display));
  drawPeople();
  loadBusyNow();
}
// who is in an event now (the first 30 people; status follows it)
async function loadBusyNow() {
  const emails = S.people.filter(p => p.email).slice(0, 30).map(p => p.email);
  if (!emails.length) return;
  const now = Date.now();
  try {
    const r = await api('POST', '/api/pim/availability', { emails, from: utcZ(now - 60e3), to: utcZ(now + 60e3) });
    const m = {};
    for (const p of r.people || []) {
      const b = periods(p).find(x => x.t0 <= now && x.t1 > now);
      if (b) m[p.email] = b.show;
    }
    S.busyNow = m;
  } catch (e) { /* the list shows what people set */ }
  drawStatus(); drawPeople();
}

function range() {
  const d = S.day;
  if (S.view === 'month') { const first = new Date(d.getFullYear(), d.getMonth(), 1); const s = addDays(first, -((first.getDay() + 6) % 7)); return [s, addDays(s, 42)]; }
  if (S.view === 'week') { const s = addDays(d, -((d.getDay() + 6) % 7)); return [s, addDays(s, 7)]; }
  if (S.view === 'day') return [d, addDays(d, 1)];
  return [d, addDays(d, 60)];
}

async function load() {
  const [s, e] = range();
  const seq = ++S.seq;
  drawBar();
  if (!S.data) S.main.replaceChildren(h('p', { class: 'dim' }, 'loading…'));
  try {
    const d = await api('GET', `/api/pim/calendar?from=${enc(utcZ(addDays(s, -1)))}&to=${enc(utcZ(addDays(e, 1)))}`);
    if (seq !== S.seq) return;
    S.data = d;
    S.me = d.me || S.me;
    S.events = [...(d.events || []).map(x => norm(x, null)), ...(d.shared || []).flatMap(a => (a.events || []).map(x => norm(x, a.account)))];
  } catch (err) {
    if (seq !== S.seq) return;
    S.data = { calendars: [], events: [], shared: [], me: [] };
    S.events = [];
    S.main.replaceChildren(h('p', { class: 'bad' }, err.message));
    drawSide();
    return;
  }
  drawBar(); drawMain(); drawSide();
}

function setView(v) {
  S.view = v;
  LS('osada.cal.view', v);
  load();
}
function step(n) {
  const d = S.day;
  if (S.view === 'month') S.day = new Date(d.getFullYear(), d.getMonth() + n, 1);
  else S.day = addDays(d, n * (S.view === 'week' ? 7 : S.view === 'day' ? 1 : 30));
  load();
}

function drawBar() {
  const [s, e] = range();
  const title = S.view === 'month' ? S.day.toLocaleDateString([], { month: 'long', year: 'numeric' })
    : S.view === 'day' ? S.day.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })
    : `${s.toLocaleDateString([], { day: 'numeric', month: 'short' })} – ${addDays(e, -1).toLocaleDateString([], { day: 'numeric', month: 'short', year: 'numeric' })}`;
  S.bar.replaceChildren(
    h('button', { type: 'button', title: 'earlier', id: 'cal-prev', onclick: () => step(-1) }, '<'),
    h('button', { type: 'button', id: 'cal-today', onclick: () => { S.day = dayStart(new Date()); load(); } }, 'today'),
    h('button', { type: 'button', title: 'later', id: 'cal-next', onclick: () => step(1) }, '>'),
    h('b', { id: 'cal-title' }, title),
    h('span', { class: 'cal-views' }, VIEWS.map(v => h('button', { type: 'button', class: S.view === v ? 'on' : '', 'data-view': v, onclick: () => setView(v) }, v))),
    h('button', { type: 'button', class: 'primary', id: 'cal-new', onclick: () => editEvent(null, { day: S.view === 'month' ? dayStart(new Date()) : S.day }) }, 'new event'));
}

// the panes: the person's own calendars (with the shared ones shown among them), then each shared
// calendar they moved to a window of its own, side by side (as maildot 0.1.8)
function panes() {
  const own = calendars().shared.filter(c => c.apart && c.isVisible !== false);
  return [{ key: 'mine', title: 'mine', list: S.events.filter(e => !apart(e.cal)) },
    ...own.map(c => ({ key: c.key, title: `shared by ${c.owner} · ${c.name || '(no name)'} · read only`, list: S.events.filter(e => e.cal === c.key) }))];
}

function drawMain() {
  const ps = panes(), after = [];
  S.nowLines = [];
  const days = S.view === 'day' ? [S.day] : Array.from({ length: 7 }, (_, i) => addDays(range()[0], i));
  const body = list => S.view === 'month' ? monthEl(list) : S.view === 'agenda' ? agendaEl(list) : timeGridEl(list, days, after);
  if (ps.length === 1) S.main.replaceChildren(body(ps[0].list));
  else S.main.replaceChildren(h('div', { class: 'cal-panes' }, ps.map(p => h('section', { class: 'win cal-pane-one' + (p.key === 'mine' ? '' : ' ext'), 'data-pane': p.key },
    h('div', { class: 'titlebar', title: p.title }, p.title), h('div', { class: 'body' }, body(p.list))))));
  for (const f of after) f();
  placeNow();
}

function chip(e, withTime) {
  return h('div', { class: evClass('cal-chip', e), style: `--c:${colorOf(e.cal)}`, title: tip(e), 'data-id': e.id, onclick: ev => { ev.stopPropagation(); openEvent(e); } },
    withTime && !e.all ? h('span', { class: 't' }, hm(new Date(e.t0)) + ' ') : null, e.title || '(no title)');
}

function monthEl(list) {
  const [s] = range();
  const today = ymd(new Date());
  const cells = WD.map(w => h('div', { class: 'cal-wd' }, WD_SHORT[w]));
  for (let i = 0; i < 42; i++) {
    const d = addDays(s, i), evs = onDay(list, d);
    const toDay = () => { S.day = d; setView('day'); };
    cells.push(h('div', { class: `cal-cell${d.getMonth() !== S.day.getMonth() ? ' out' : ''}${ymd(d) === today ? ' today' : ''}`, 'data-day': ymd(d),
      title: 'double-click: a new event', ondblclick: () => editEvent(null, { day: d }) },
      h('a', { class: 'cal-n', title: 'the day', onclick: toDay }, String(d.getDate())),
      ...evs.slice(0, 4).map(e => chip(e, true)),
      evs.length > 4 ? h('a', { class: 'cal-more', onclick: toDay }, `+${evs.length - 4} more`) : null));
  }
  return h('div', { class: 'cal-month' }, cells);
}

// overlapping events side by side
function layout(evs) {
  const out = [];
  let cluster = [], cols = [], end = -Infinity;
  const flush = () => { for (const x of cluster) x.n = cols.length; out.push(...cluster); cluster = []; cols = []; };
  for (const e of [...evs].sort((a, b) => a.t0 - b.t0 || b.t1 - a.t1)) {
    if (e.t0 >= end) { flush(); end = -Infinity; }
    let i = cols.findIndex(t => t <= e.t0);
    if (i < 0) { i = cols.length; cols.push(0); }
    cols[i] = Math.max(e.t1, e.t0 + Q);
    cluster.push({ e, i, n: 0 });
    end = Math.max(end, e.t1, e.t0 + Q);
  }
  flush();
  return out;
}
const px = ms => ms / 3600e3 * HOUR_PX;

function dayColumn(list, d) {
  const t0 = d.getTime(), t1 = addDays(d, 1).getTime();
  const isToday = ymd(d) === ymd(new Date());
  const col = h('div', { class: 'cal-col' + (isToday ? ' today' : ''), style: `height:${24 * HOUR_PX}px`, 'data-day': ymd(d), title: 'click: a new event' });
  const hours = S.mine && S.mine.hours;
  for (const [a, b] of offSpans(hours, t0, t1)) col.append(h('div', { class: 'cal-off', style: `top:${px(a - t0)}px;height:${px(b - a)}px` }));
  for (const { e, i, n } of layout(onDay(list, d).filter(x => !x.all))) {
    const a = Math.max(e.t0, t0), b = Math.min(e.t1, t1);
    col.append(h('div', { class: evClass('cal-ev', e), style: `--c:${colorOf(e.cal)};top:${px(a - t0)}px;height:${Math.max(18, px(b - a) - 1)}px;left:${(i / n) * 100}%;width:${100 / n}%`,
      title: tip(e), 'data-id': e.id, onclick: ev => { ev.stopPropagation(); openEvent(e); } },
      h('div', { class: 't' }, timeText(e)), h('div', { class: 'n' }, e.title || '(no title)'), e.where ? h('div', { class: 'w' }, e.where) : null,
      e.people.length > 1 ? h('div', { class: 'w' }, `${e.people.length} people`) : null));
  }
  if (isToday) { const el = h('div', { class: 'cal-now' }); S.nowLines.push({ el, t0 }); col.append(el); }
  col.addEventListener('click', ev => {
    if (ev.target !== col) return;
    const y = ev.clientY - col.getBoundingClientRect().top;
    const start = new Date(t0 + Math.floor(y / HOUR_PX * 2) * 30 * 60e3);
    editEvent(null, { start });
  });
  return col;
}
function placeNow() {
  for (const { el, t0 } of S.nowLines) el.style.top = `${px(Date.now() - t0)}px`;
}

function timeGridEl(list, days, after) {
  const today = ymd(new Date());
  const cols = `grid-template-columns: 48px repeat(${days.length}, minmax(0, 1fr))`;
  const head = h('div', { class: 'cal-tg-head', style: cols }, h('div', {}),
    days.map(d => h('a', { class: 'cal-dh' + (ymd(d) === today ? ' today' : ''), onclick: () => { S.day = d; setView('day'); } },
      d.toLocaleDateString([], { weekday: 'short', day: 'numeric', month: days.length > 1 ? 'numeric' : 'long' }))));
  const allRow = h('div', { class: 'cal-tg-all', style: cols }, h('div', { class: 'cal-gut' }, 'all day'),
    days.map(d => h('div', { class: 'cal-allcell', title: 'double-click: a new all-day event', ondblclick: () => editEvent(null, { day: d, allDay: true }) },
      onDay(list, d).filter(e => e.all).map(e => chip(e, false)))));
  const gutter = h('div', { class: 'cal-gut' }, Array.from({ length: 24 }, (_, i) => h('div', { class: 'cal-hr', style: `height:${HOUR_PX}px` }, i ? `${pad(i)}:00` : '')));
  const scroll = h('div', { class: 'cal-tg-scroll' }, h('div', { class: 'cal-tg-body', style: cols }, gutter, days.map(d => dayColumn(list, d))));
  const first = (S.mine && S.mine.hours) ? Math.min(...days.map(d => { const o = offSpans(S.mine.hours, d.getTime(), addDays(d, 1).getTime()); return o.length && o[0][0] === d.getTime() ? (o[0][1] - d.getTime()) / 3600e3 : 24; })) : 8;
  after.push(() => { scroll.scrollTop = Math.max(0, (first >= 24 ? 8 : first) - 1) * HOUR_PX; });
  return h('div', { class: 'cal-tg' }, head, allRow, scroll);
}

function agendaEl(list) {
  const [s, e] = range();
  const rows = [];
  for (let d = s; d < e; d = addDays(d, 1)) {
    const evs = onDay(list, d);
    if (!evs.length) continue;
    rows.push(h('div', { class: 'cal-ag-day' + (ymd(d) === ymd(new Date()) ? ' today' : '') }, d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' })));
    for (const x of evs) rows.push(h('a', { class: evClass('cal-ag-row', x), style: `--c:${colorOf(x.cal)}`, 'data-id': x.id, onclick: () => openEvent(x) },
      h('span', { class: 't' }, timeText(x)), h('b', {}, x.title || '(no title)'),
      x.where ? h('span', { class: 'dim' }, x.where) : null,
      x.people.length > 1 ? h('span', { class: 'dim' }, `${x.people.length} people`) : null,
      x.myAnswer ? h('span', { class: 'dim' }, `you: ${ANSWER[x.myAnswer] ? ANSWER[x.myAnswer][1] : x.myAnswer}`) : null,
      h('span', { class: 'dim' }, SHOW_LABEL[x.show])));
  }
  return h('div', { class: 'cal-agenda' }, rows.length ? rows : h('p', { class: 'dim' }, 'nothing in these 60 days'));
}

// ---- the side ----

function drawSide() { drawStatus(); drawInvites(); drawCals(); }

function untilTime(v) {
  const n = new Date();
  if (v === '1h') return utcZ(Date.now() + 3600e3);
  if (v === '4h') return utcZ(Date.now() + 4 * 3600e3);
  if (v === 'today') return utcZ(addDays(dayStart(n), 1));
  if (v === 'week') return utcZ(addDays(dayStart(n), 7 - ((n.getDay() + 6) % 7)));
  return null;
}

// (not while they type their note, unless `force`)
function drawStatus(force) {
  if (!S.sStatus || (!force && S.sStatus.contains(document.activeElement) && document.activeElement.tagName === 'INPUT')) return;
  const mine = S.mine || {};
  const pr = mine.presence || {};
  const cur = myStatus();
  let st = pr.status && (!pr.until || Date.parse(pr.until) > Date.now()) ? pr.status : 'auto', until = '';
  const note = h('input', { placeholder: 'a note: in Brno, back at 14:00…', value: (pr && pr.note) || '', maxlength: 200, id: 'cal-status-note', style: 'width:100%' });
  const set = async () => {
    try {
      S.mine = { ...S.mine, ...(await api('POST', '/api/pim/presence', { status: st, note: note.value, until: st === 'auto' ? null : untilTime(until) })) };
      status('status set', 'ok');
    } catch (e) { status(e.message, 'bad'); }
    drawStatus(true); drawPeople();
  };
  S.sStatus.replaceChildren(win('my status',
    h('div', { class: 'cal-me' }, dot(cur.s), h('b', { id: 'cal-my-status' }, STATUS_LABEL[cur.s]), cur.why ? h('span', { class: 'dim' }, cur.why) : null),
    mine.error ? h('p', { class: 'bad' }, mine.error) : null,
    h('div', { class: 'cal-row' }, select(SET_STATUS, st, v => { st = v; }, { id: 'cal-status' }), select(UNTIL, '', v => { until = v; }, { id: 'cal-until' })),
    note,
    h('div', { class: 'cal-row' }, h('button', { type: 'button', id: 'cal-status-set', onclick: set }, 'set'),
      h('button', { type: 'button', id: 'cal-hours', onclick: hoursDialog }, 'working hours…')),
    h('div', { class: 'dim', id: 'cal-hours-text' }, hoursText(mine.hours))));
}

function drawInvites() {
  const seen = new Set();
  const asks = S.upcoming.filter(e => e.myAnswer === 'needs-action' && e.t1 > Date.now() && !seen.has(e.series) && seen.add(e.series));
  S.sInv.replaceChildren(...(asks.length ? [win(`invitations (${asks.length})`, asks.slice(0, 20).map(e => h('div', { class: 'cal-inv', 'data-id': e.id },
    h('a', { onclick: () => openEvent(e) }, h('b', {}, e.title || '(no title)')),
    h('div', { class: 'dim' }, `${new Date(e.t0).toLocaleDateString([], { weekday: 'short', day: 'numeric', month: 'short' })} ${timeText(e)} · from ${e.organizer}`),
    answerButtons(e))))] : []));
}

function answerButtons(e, after) {
  const go = async answer => {
    try { await api('POST', '/api/pim/calendar/event/reply', { id: e.series, answer }); status(`answered: ${ANSWER[answer][1]}`, 'ok'); if (after) after(); reload(); }
    catch (err) { status(err.message, 'bad'); }
  };
  return h('div', { class: 'cal-row' }, [['accepted', 'accept'], ['tentative', 'maybe'], ['declined', 'decline']].map(([a, l]) =>
    h('button', { type: 'button', class: e.myAnswer === a ? 'on' : '', 'data-answer': a, onclick: () => go(a) }, l)));
}

function drawCals() {
  const { own, shared } = calendars();
  const row = c => h('div', { class: 'cal-cal', 'data-cal': c.key },
    check(c.isVisible !== false, on => {
      if (c.account) { S.prefs.hidden = S.prefs.hidden.filter(k => k !== c.key).concat(on ? [] : [c.key]); savePrefs(); }
      else calSet({ op: 'update', id: c.id, visible: on });
    }, { title: 'show it' }),
    c.account ? h('span', { class: 'swatch', style: `background:${c.color}` })
      : h('input', { type: 'color', value: /^#[0-9a-f]{6}$/i.test(c.color) ? c.color : '#4a90d9', title: 'its colour', onchange: e => calSet({ op: 'update', id: c.id, color: e.target.value }) }),
    h('span', { class: 'n', title: c.account ? `${c.name} (${c.owner}'s, shared with you)` : c.name }, c.name || '(no name)'),
    c.apart ? h('span', { class: 'tag', title: 'in a window of its own' }, '⧉') : null,
    c.account ? h('a', { class: 'cal-cal-menu', title: 'where it shows, its colour', 'data-menu': c.key, onclick: () => sharedMenu(c) }, '…')
      : h('a', { class: 'cal-cal-menu', title: 'rename, share, delete', 'data-menu': c.key, onclick: () => calMenu(c) }, '…'));
  const groups = {};
  for (const c of shared) (groups[c.owner] = groups[c.owner] || []).push(c);
  const errs = ((S.data && S.data.shared) || []).filter(a => a.error);
  S.sCals.replaceChildren(win('calendars', own.map(row),
    h('div', { class: 'cal-row' }, h('button', { type: 'button', id: 'cal-cal-new', onclick: calNew }, 'new calendar')),
    ...Object.entries(groups).map(([owner, list]) => h('div', { class: 'cal-shared' }, h('div', { class: 'cal-group' }, `${owner}'s, shared with you`), list.map(row))),
    errs.map(a => h('p', { class: 'warn' }, a.error))));
}

async function calSet(body) {
  try { const r = await api('POST', '/api/pim/calendars', body); load(); return r; } catch (e) { status(e.message, 'bad'); return null; }
}

// a calendar shared with the person: in their calendar or in a window of its own, shown or not,
// a colour of their own
function sharedMenu(c) {
  let where = c.apart ? 'apart' : 'here', shown = c.isVisible !== false, color = /^#[0-9a-f]{6}$/i.test(c.color) ? c.color : '#4a90d9';
  const m = modal(`shared: ${c.name}`, h('div', { class: 'stack' },
    h('div', { class: 'dim' }, `${c.owner}'s calendar, shared with you (read only)`),
    h('label', { class: 'cal-row' }, 'show it ', select([['here', 'in my calendar, with mine'], ['apart', 'in a window of its own, beside mine']], where, v => { where = v; }, { id: 'cal-shared-where' })),
    h('label', { class: 'cal-row' }, check(shown, v => { shown = v; }, { id: 'cal-shared-shown' }), 'shown'),
    h('label', { class: 'cal-row' }, 'colour ', h('input', { type: 'color', value: color, id: 'cal-shared-color', onchange: e => { color = e.target.value; } }))), [
    h('button', { type: 'button', onclick: () => m.close() }, 'cancel'),
    h('button', { type: 'button', class: 'primary', id: 'cal-shared-save', onclick: () => {
      S.prefs.apart = S.prefs.apart.filter(k => k !== c.key).concat(where === 'apart' ? [c.key] : []);
      S.prefs.hidden = S.prefs.hidden.filter(k => k !== c.key).concat(shown ? [] : [c.key]);
      S.prefs.colors = { ...S.prefs.colors, [c.key]: color };
      m.close(); savePrefs();
    } }, 'save')], { cls: 'pickmodal' });
}

function calNew() {
  const name = h('input', { placeholder: 'its name', id: 'cal-cal-name', style: 'width:100%' });
  let color = PALETTE[calendars().own.length % PALETTE.length];
  const m = modal('a new calendar', h('div', { class: 'stack' }, name, h('label', { class: 'cal-row' }, 'colour ', h('input', { type: 'color', value: color, onchange: e => { color = e.target.value; } }))), [
    h('button', { type: 'button', onclick: () => m.close() }, 'cancel'),
    h('button', { type: 'button', class: 'primary', id: 'cal-cal-create', onclick: async () => {
      if (!name.value.trim()) { name.focus(); return; }
      if (await calSet({ op: 'create', name: name.value.trim(), color })) { m.close(); status('calendar made', 'ok'); }
    } }, 'make')], { cls: 'pickmodal' });
  name.focus();
}

function calMenu(c) {
  const name = h('input', { value: c.name || '', id: 'cal-cal-rename', style: 'width:100%' });
  const share = h('textarea', { rows: 3, id: 'cal-cal-share', placeholder: 'their addresses, one a line (people on your mail server)', style: 'width:100%' });
  let was = '';
  api('POST', '/api/pim/calendars', { op: 'who', id: c.id }).then(r => { was = (r.with || []).map(p => p.email).join('\n'); share.value = was; }).catch(() => {});
  const m = modal(`calendar: ${c.name}`, h('div', { class: 'stack' }, h('label', {}, 'name'), name,
    h('label', {}, 'shared with (they can read it)'), share,
    h('p', { class: 'dim' }, 'Sharing works with people whose mailbox is on your mail server; include anyone else in events.')), [
    calendars().own.length > 1 ? h('button', { type: 'button', class: 'danger', id: 'cal-cal-delete', onclick: () => {
      m.close();
      confirmModal('delete the calendar', `Delete "${c.name}" and every event in it?`, async () => { if (await calSet({ op: 'delete', id: c.id })) status('calendar deleted', 'ok'); });
    } }, 'delete') : null,
    h('button', { type: 'button', onclick: () => m.close() }, 'cancel'),
    h('button', { type: 'button', class: 'primary', id: 'cal-cal-save', onclick: async () => {
      if (name.value.trim() && name.value.trim() !== c.name && !(await calSet({ op: 'update', id: c.id, name: name.value.trim() }))) return;
      const list = share.value.split(/[\s,;]+/).map(s => s.trim()).filter(Boolean);
      if (list.join('\n') !== was.trim() && !(await calSet({ op: 'share', id: c.id, share: list }))) return;
      m.close(); status('saved', 'ok');
    } }, 'save')].filter(Boolean), { cls: 'pickmodal' });
}

function drawPeople() {
  if (!S.plist || !S.people) return;
  const q = S.pq.value.trim().toLowerCase();
  const list = S.people.filter(p => !q || [p.display, p.name, p.email, p.ou].some(x => String(x || '').toLowerCase().includes(q)));
  S.plist.replaceChildren(...(list.length ? list.slice(0, 300).map(p => {
    const st = personStatus(p);
    return h('a', { class: 'cal-person-row', 'data-email': p.email || '', onclick: () => personDialog(p) }, dot(st.s),
      h('span', { class: 'n' }, p.display + (p.me ? ' (you)' : '')), h('span', { class: 'dim' }, ` ${STATUS_LABEL[st.s]}${st.why ? ' · ' + st.why : ''}`),
      h('div', { class: 'dim ou' }, `${p.email || ''} · ${ouLabel(p.ou)}`));
  }) : [h('p', { class: 'dim' }, q ? 'nobody matches' : 'nobody')]));
}

function personDialog(p) {
  const st = personStatus(p);
  const strip = availStrip({ people: () => [{ email: p.email, name: p.display, known: true }], slot: () => null, day: S.day });
  const m = modal(p.display, h('div', { class: 'stack' },
    h('div', { class: 'cal-me' }, dot(st.s), h('b', {}, STATUS_LABEL[st.s]), st.why ? h('span', { class: 'dim' }, st.why) : null),
    h('div', { class: 'dim' }, `${p.email} · ${ouLabel(p.ou)}`),
    h('div', {}, 'working hours: ', h('span', { class: 'dim' }, hoursText(p.me ? (S.mine || {}).hours : p.hours))),
    h('div', { class: 'cal-group' }, 'their day'), strip.el), [
    h('button', { type: 'button', onclick: () => m.close() }, 'close'),
    p.me ? null : h('button', { type: 'button', class: 'primary', onclick: () => { m.close(); editEvent(null, { day: S.day, people: [p] }); } }, 'new event with them')].filter(Boolean), { cls: 'pickmodal cal-dialog' });
  strip.refresh();
}

function hoursDialog() {
  const cur = (S.mine && S.mine.hours) || { tz: MYTZ, days: { mo: [['09:00', '17:00']], tu: [['09:00', '17:00']], we: [['09:00', '17:00']], th: [['09:00', '17:00']], fr: [['09:00', '17:00']] } };
  let zones = [MYTZ];
  try { zones = Intl.supportedValuesOf('timeZone'); } catch (e) { /* older browsers */ }
  for (const z of [cur.tz, MYTZ]) if (!zones.includes(z)) zones = [z, ...zones];
  let tz = cur.tz;
  const t = v => h('input', { type: 'time', value: v || '', step: 900 });
  const rows = WD.map(w => {
    const r = cur.days[w] || [];
    const x = { w, a1: t(r[0] && r[0][0] || '09:00'), b1: t(r[0] && r[0][1] || '17:00'), a2: t(r[1] && r[1][0]), b2: t(r[1] && r[1][1]) };
    x.on = check(r.length > 0, () => {}, { 'data-day': w });
    x.el = h('div', { class: 'cal-row cal-hours-row', 'data-day': w }, h('label', { class: 'cal-wdname' }, x.on, ' ', WD_LONG[w]), x.a1, '–', x.b1, h('span', { class: 'dim' }, ' and '), x.a2, '–', x.b2);
    return x;
  });
  const save = async v => {
    try { S.mine = { ...S.mine, ...(await api('POST', '/api/pim/presence', v)) }; status('working hours saved', 'ok'); drawStatus(true); drawPeople(); drawMain(); return true; }
    catch (e) { status(e.message, 'bad'); return false; }
  };
  const m = modal('working hours', h('div', { class: 'stack' },
    h('p', { class: 'dim' }, 'When you are presumed available. People who include you in an event see them, and set to automatic your status follows them and your calendar.'),
    h('div', { class: 'cal-row' }, 'time zone ', select(zones.map(z => [z, z]), tz, v => { tz = v; }, { id: 'cal-hours-tz' })),
    rows.map(r => r.el)), [
    h('button', { type: 'button', id: 'cal-hours-none', onclick: async () => { if (await save({ clear_hours: true })) m.close(); } }, 'no working hours'),
    h('button', { type: 'button', onclick: () => m.close() }, 'cancel'),
    h('button', { type: 'button', class: 'primary', id: 'cal-hours-save', onclick: async () => {
      const days = {};
      for (const r of rows) {
        if (!r.on.checked) continue;
        const l = [];
        if (r.a1.value && r.b1.value) l.push([r.a1.value.slice(0, 5), r.b1.value.slice(0, 5)]);
        if (r.a2.value && r.b2.value) l.push([r.a2.value.slice(0, 5), r.b2.value.slice(0, 5)]);
        if (l.some(([a, b]) => a >= b)) { status(`${WD_LONG[r.w]}: it ends before it starts`, 'bad'); return; }
        if (l.length) days[r.w] = l;
      }
      if (await save({ hours: { tz, days } })) m.close();
    } }, 'save')], { cls: 'pickmodal' });
}

// ---- availability: people's day as a bar each (their working hours, their busy times) ----

function availStrip(o) {
  const el = h('div', { class: 'cal-avail' });
  let day = dayStart(new Date(o.day || Date.now())), res = null, key = '', seq = 0;
  const known = () => o.people().filter(p => p.known !== false && p.email);
  const ignored = b => o.ignore && Math.abs(b.t0 - o.ignore.t0) < 60e3 && Math.abs(b.t1 - o.ignore.t1) < 60e3;
  const fetchDay = async () => {
    const emails = known().map(p => p.email.toLowerCase());
    const k = ymd(day) + '|' + emails.join(',');
    if (k === key && res) return true;
    const my = ++seq;
    try {
      const r = emails.length ? await api('POST', '/api/pim/availability', { emails, from: utcZ(day), to: utcZ(addDays(day, 1)) }) : { people: [] };
      if (my !== seq) return false;
      res = r.people || []; key = k;
      return true;
    } catch (err) {
      if (my !== seq) return false;
      el.replaceChildren(h('p', { class: 'bad' }, err.message));
      return false;
    }
  };
  const draw = () => {
    const t0 = day.getTime(), t1 = addDays(day, 1).getTime(), W = t1 - t0;
    const pct = t => `${((t - t0) / W * 100).toFixed(3)}%`, wid = ms => `${(ms / W * 100).toFixed(3)}%`;
    const sl = o.slot();
    const rows = o.people().map(p => {
      const a = (res || []).find(x => x.email === (p.email || '').toLowerCase());
      const bar = h('div', { class: 'cal-av-bar' + (o.setStart ? ' pick' : '') });
      if (o.setStart) bar.addEventListener('click', ev => { const r = bar.getBoundingClientRect(); o.setStart(Math.round((t0 + (ev.clientX - r.left) / r.width * W) / Q) * Q); });
      if (a && a.hours) for (const [x, y] of offSpans(a.hours, t0, t1)) bar.append(h('div', { class: 'cal-av-off', style: `left:${pct(x)};width:${wid(y - x)}` }));
      for (const b of periods(a)) {
        const x = Math.max(t0, b.t0), y = Math.min(t1, b.t1);
        if (y <= x || ignored(b)) continue;
        bar.append(h('div', { class: `cal-av-busy show-${b.show}`, style: `left:${pct(x)};width:${wid(y - x)}`, title: `${SHOW_LABEL[b.show] || b.show} ${hm(new Date(x))}–${hm(new Date(y))}` }));
      }
      if (sl && sl.t1 > t0 && sl.t0 < t1) bar.append(h('div', { class: 'cal-av-slot', style: `left:${pct(Math.max(t0, sl.t0))};width:${wid(Math.min(t1, sl.t1) - Math.max(t0, sl.t0))}` }));
      const st = a && a.known ? statusOf(a.presence, a.hours, null) : null;
      return h('div', { class: 'cal-av-row', 'data-email': p.email || '' },
        h('div', { class: 'cal-av-who', title: `${p.email}${st ? ' · ' + STATUS_LABEL[st.s] : ''}` }, st ? dot(st.s) : dot('unset'), p.name || p.email,
          p.known === false || (a && !a.known) ? h('span', { class: 'dim' }, ' · outside osada') : a && a.error ? h('span', { class: 'bad' }, ' · not readable') : null),
        bar);
    });
    const scale = h('div', { class: 'cal-av-row cal-av-scale' },
      h('div', { class: 'cal-av-who' }, h('a', { onclick: () => shift(-1), title: 'the day before' }, '◀'), ' ', day.toLocaleDateString([], { weekday: 'short', day: 'numeric', month: 'short' }), ' ',
        h('a', { onclick: () => shift(1), title: 'the day after' }, '▶')),
      h('div', { class: 'cal-av-bar' }, [0, 3, 6, 9, 12, 15, 18, 21].map(i => h('span', { class: 'cal-av-tick', style: `left:${i / 24 * 100}%` }, pad(i)))));
    el.replaceChildren(scale, ...rows,
      h('div', { class: 'cal-av-legend dim' }, h('span', { class: 'cal-av-key busy' }), 'busy ', h('span', { class: 'cal-av-key tentative' }), 'tentative ',
        h('span', { class: 'cal-av-key unavailable' }), 'not available ', h('span', { class: 'cal-av-key off' }), 'off hours',
        o.setStart ? ' · click a bar to move the event there' : ''),
      o.setStart && known().length ? h('div', { class: 'cal-row' }, h('button', { type: 'button', id: 'cal-find', onclick: find }, 'find the next time everyone is free')) : null);
  };
  const shift = async n => { day = addDays(day, n); if (await fetchDay()) draw(); };
  const refresh = async () => {
    const sl = o.slot();
    if (sl) day = dayStart(new Date(sl.t0));
    if (await fetchDay()) draw();
  };
  // the first time from the event's start on (14 days) when everyone known is free and at work
  const find = async () => {
    const sl = o.slot();
    if (!sl) return;
    const dur = Math.max(Q, sl.t1 - sl.t0);
    const from = Math.ceil(Math.max(Date.now(), sl.t0) / Q) * Q, to = from + 14 * 86400e3, N = Math.floor((to - from) / Q);
    let r;
    try { r = await api('POST', '/api/pim/availability', { emails: known().map(p => p.email.toLowerCase()), from: utcZ(from), to: utcZ(to) }); }
    catch (err) { status(err.message, 'bad'); return; }
    const ok = new Array(N).fill(true);
    for (const p of (r.people || []).filter(x => x.known && !x.error)) {
      if (p.hours) for (let i = 0; i < N; i++) if (ok[i] && !inHours(p.hours, from + i * Q)) ok[i] = false;
      for (const b of periods(p)) {
        if (ignored(b)) continue;
        const a = Math.max(0, Math.floor((b.t0 - from) / Q)), z = Math.min(N, Math.ceil((b.t1 - from) / Q));
        for (let i = a; i < z; i++) ok[i] = false;
      }
    }
    const k = Math.ceil(dur / Q);
    for (let i = 0; i + k <= N; i++) {
      let all = true;
      for (let j = i; j < i + k; j++) if (!ok[j]) { all = false; break; }
      if (all) { o.setStart(from + i * Q); status(`everyone is free ${new Date(from + i * Q).toLocaleString([], { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })}`, 'ok'); return; }
    }
    status('no time when everyone is free and at work in the next 14 days', 'bad');
  };
  return { el, refresh, redraw: () => { if (res) draw(); } };
}

// ---- an event: what it is, and changing it ----

function openEvent(e) {
  const cal = calOf(e.cal);
  const day = new Date(e.t0);
  const when = e.all
    ? (e.t1 - e.t0 > 86400e3 + 3600e3 ? `${day.toLocaleDateString()} – ${new Date(e.t1 - 86400e3).toLocaleDateString()}` : day.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })) + ', all day'
    : `${day.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })}, ${timeText(e)}`;
  const kv = (k, v) => v ? h('div', { class: 'cal-kv' }, h('span', { class: 'k' }, k), h('span', {}, v)) : null;
  const rr = e.recurrenceRule;
  const answers = e.people.map(p => {
    const [mark, label] = ANSWER[p.status] || ['', p.status];
    const os = S.people.find(x => (x.email || '').toLowerCase() === p.email);
    return h('div', { class: 'cal-pp', 'data-email': p.email }, h('span', { class: `ans ${p.status}`, title: label }, mark), ' ', p.name || (os && os.display) || p.email,
      h('span', { class: 'dim' }, ` ${p.email}${p.email === e.organizer ? ' · organiser' : ''} · ${label}${os ? ' · ' + ouLabel(os.ou) : ''}`));
  });
  const m = modal(e.title || '(no title)', h('div', { class: 'stack cal-pop' },
    h('div', { class: 'cal-pop-when' }, when),
    e.repeats ? h('div', { class: 'cal-kv', id: 'cal-pop-repeat' }, h('span', { class: 'k' }, 'repeats'), h('span', {}, rr ? repeatText(rr) : '…')) : null,
    kv('calendar', cal ? (cal.account ? `${cal.name} (${cal.owner}'s)` : cal.name) : null),
    kv('shows as', SHOW_LABEL[e.show]),
    kv('private', e.privacy === 'private' ? 'yes: others see only that the time is taken' : null),
    kv('reminder', e.alertMin != null ? (REMIND.find(([v]) => v === String(e.alertMin)) || [0, `${e.alertMin} minutes before`])[1] : null),
    kv('where', e.where),
    e.description ? h('div', { class: 'cal-notes' }, e.description) : null,
    e.people.length ? h('div', { class: 'cal-group' }, `people (${e.people.length})`) : null, answers,
    e.myAnswer ? h('div', { class: 'cal-group' }, 'your answer') : null,
    e.myAnswer ? answerButtons(e, () => m.close()) : null), [
    !e.shared ? h('button', { type: 'button', class: 'danger', id: 'cal-ev-delete', onclick: () => { m.close(); deleteEvent(e); } }, 'delete') : null,
    !e.shared ? h('button', { type: 'button', id: 'cal-ev-copy', title: 'a new event like this one', onclick: () => { m.close(); editEvent(e, { mode: 'copy' }); } }, 'copy') : null,
    h('button', { type: 'button', onclick: () => m.close() }, 'close'),
    e.iOrganize ? h('button', { type: 'button', class: 'primary', id: 'cal-ev-edit', onclick: () => { m.close(); editWhich(e); } }, 'edit') : null].filter(Boolean), { cls: 'pickmodal cal-dialog' });
  if (e.repeats && !rr && !e.shared) seriesOf(e).then(b => {
    const el = m.node.querySelector('#cal-pop-repeat span:last-child');
    if (el) el.textContent = b.recurrenceRule ? repeatText(b.recurrenceRule) : 'one of a series';
  }).catch(() => { const el = m.node.querySelector('#cal-pop-repeat span:last-child'); if (el) el.textContent = 'one of a series'; });
}

function repeatText(rr) {
  const n = rr.interval > 1 ? rr.interval : 1;
  const unit = { daily: 'day', weekly: 'week', monthly: 'month', yearly: 'year' }[rr.frequency] || rr.frequency;
  let s = n > 1 ? `every ${n} ${unit}s` : `every ${unit}`;
  if (rr.byDay && rr.byDay.length) s += ` on ${rr.byDay.map(d => WD_SHORT[d.day] || d.day).join(', ')}`;
  if (rr.count) s += `, ${rr.count} times`;
  else if (rr.until) s += `, until ${new Date(rr.until.slice(0, 10)).toLocaleDateString()}`;
  return s;
}

// one of a series: this one or all of them
function which(title, one, all) {
  const m = modal(title, h('p', {}, 'This event repeats.'), [
    h('button', { type: 'button', onclick: () => m.close() }, 'cancel'),
    h('button', { type: 'button', id: 'cal-which-one', onclick: () => { m.close(); one(); } }, 'only this one'),
    h('button', { type: 'button', class: 'primary', id: 'cal-which-all', onclick: () => { m.close(); all(); } }, 'all of them')], { cls: 'pickmodal' });
}

async function seriesOf(e) {
  const r = await api('GET', `/api/pim/calendar/event?id=${enc(e.series)}`);
  return norm(r.event, null);
}

function editWhich(e) {
  if (!e.repeats || !e.recurrenceId) {
    if (e.repeats) seriesOf(e).then(b => editEvent(b, { mode: 'series' })).catch(err => status(err.message, 'bad'));
    else editEvent(e, { mode: 'series' });
    return;
  }
  which('change a repeating event', () => editEvent(e, { mode: 'one' }),
    () => seriesOf(e).then(b => editEvent(b, { mode: 'series' })).catch(err => status(err.message, 'bad')));
}

function deleteEvent(e) {
  const told = e.iOrganize && e.people.length > 1 ? ' The people included are told.' : '';
  const go = async instance => {
    try { await api('POST', '/api/pim/calendar/event/delete', { id: e.series, instance }); status(instance ? 'that one skipped' : 'deleted', 'ok'); reload(); }
    catch (err) { status(err.message, 'bad'); }
  };
  if (e.repeats && e.recurrenceId) which('delete a repeating event', () => go(e.recurrenceId), () => confirmModal('delete the series', `Delete every "${e.title}"?${told}`, () => go(null)));
  else confirmModal('delete the event', `Delete "${e.title || '(no title)'}"?${told}`, () => go(null));
}

// the event dialog: a new event (e null, or a copy), all of a series, or one occurrence
function editEvent(e, opts) {
  opts = opts || {};
  const mode = !e ? 'new' : opts.mode || 'series';
  const fresh = mode === 'new' || mode === 'copy';
  const { own } = calendars();
  if (!own.length) { status('no calendar of yours yet on the mail server', 'bad'); return; }
  let start;
  if (e) start = new Date(e.t0);
  else if (opts.start) start = opts.start;
  else { start = new Date(opts.day || Date.now()); const n = new Date(); start.setHours(ymd(start) === ymd(n) ? Math.min(23, n.getHours() + 1) : 10, 0, 0, 0); }
  let dur = e ? e.t1 - e.t0 : (opts.allDay ? 86400e3 : 3600e3);
  let allDay = e ? e.all : !!opts.allDay;
  let cal = e && !e.shared ? e.cal : (own.find(c => c.isDefault) || own[0]).key;
  let show = e ? e.show : (allDay ? 'free' : 'busy'), showTouched = !!e;
  let priv = !!(e && e.privacy === 'private');
  let remind = e && e.alertMin != null ? String(e.alertMin) : '';
  const title = h('input', { placeholder: 'title', id: 'cal-ev-title', value: e ? (e.title || '') : '', style: 'width:100%' });
  const sDate = h('input', { type: 'date', id: 'cal-ev-date' });
  const sTime = h('input', { type: 'time', id: 'cal-ev-time', step: 300 });
  const eDate = h('input', { type: 'date', id: 'cal-ev-end-date' });
  const eTime = h('input', { type: 'time', id: 'cal-ev-end-time', step: 300 });
  const where = h('input', { placeholder: 'where', id: 'cal-ev-where', value: e ? e.where : '', style: 'width:100%' });
  const notes = h('textarea', { rows: 3, placeholder: 'notes', id: 'cal-ev-notes', style: 'width:100%' });
  notes.value = e ? (e.description || '') : '';
  const setInputs = () => {
    sDate.value = ymd(start); sTime.value = hm(start);
    const end = allDay ? new Date(start.getTime() + Math.max(86400e3, dur) - 86400e3) : new Date(start.getTime() + dur);
    eDate.value = ymd(end); eTime.value = hm(end);
    for (const x of [sTime, eTime]) x.hidden = allDay;
  };
  const slot = () => {
    if (allDay) {
      const a = fromLocal(`${sDate.value}T00:00:00`), b = fromLocal(`${eDate.value}T00:00:00`);
      return { t0: a, t1: addDays(new Date(b), 1).getTime() };
    }
    return { t0: fromLocal(`${sDate.value}T${sTime.value || '00:00'}:00`), t1: fromLocal(`${eDate.value}T${eTime.value || '00:00'}:00`) };
  };
  const onStart = () => { const s = slot(); if (!isNaN(s.t0)) { start = new Date(s.t0); setInputs(); strip.refresh(); } };
  const onEnd = () => { const s = slot(); if (s.t1 > s.t0) dur = s.t1 - s.t0; else status('it ends before it starts', 'bad'); strip.redraw(); };
  sDate.addEventListener('change', onStart); sTime.addEventListener('change', onStart);
  eDate.addEventListener('change', onEnd); eTime.addEventListener('change', onEnd);

  // repeating
  const rr = (e && mode !== 'one' && e.recurrenceRule) || null;
  let freq = rr ? rr.frequency : '';
  const every = h('input', { type: 'number', min: 1, max: 999, value: (rr && rr.interval) || 1, id: 'cal-ev-every', style: 'width:4.5em' });
  const days = new Set(((rr && rr.byDay) || []).map(x => x.day));
  let ends = rr && rr.count ? 'count' : rr && rr.until ? 'until' : 'never';
  const count = h('input', { type: 'number', min: 1, max: 5000, value: (rr && rr.count) || 10, id: 'cal-ev-count', style: 'width:5em' });
  const until = h('input', { type: 'date', id: 'cal-ev-until', value: rr && rr.until ? rr.until.slice(0, 10) : '' });
  const unit = h('span', {});
  const wdays = h('span', { class: 'cal-wdays' }, WD.map(w => h('label', {}, check(days.has(w), on => { if (on) days.add(w); else days.delete(w); }, { 'data-day': w }), WD_SHORT[w])));
  const endsSel = select([['never', 'for ever'], ['count', 'this many times:'], ['until', 'until:']], ends, v => { ends = v; drawRep(); }, { id: 'cal-ev-ends' });
  const repMore = h('div', { class: 'cal-row cal-rep' });
  const drawRep = () => {
    unit.textContent = UNIT[freq] || '';
    count.hidden = ends !== 'count'; until.hidden = ends !== 'until';
    repMore.replaceChildren(...(freq ? ['every ', every, unit, freq === 'weekly' ? wdays : null, endsSel, count, until].filter(Boolean) : []));
  };
  const repSel = select(REPEAT, freq, v => { freq = v; drawRep(); }, { id: 'cal-ev-repeat' });

  // people
  const chosen = [];
  const me = S.me;
  if (e && mode !== 'one') for (const p of e.people) if (!me.includes(p.email)) {
    const os = S.people.find(x => (x.email || '').toLowerCase() === p.email);
    chosen.push({ email: p.email, name: p.name || (os && os.display) || '', ou: os && os.ou, known: !!os, answer: mode === 'copy' ? null : p.status });
  }
  for (const p of opts.people || []) chosen.push({ email: p.email, name: p.display, ou: p.ou, known: true });
  const pin = h('input', { placeholder: 'include people: a name, a group of the organisation or an address, then Enter', id: 'cal-people-in', autocomplete: 'off', style: 'width:100%' });
  const sugg = h('div', { class: 'cal-sugg', hidden: true, id: 'cal-sugg' });
  const chips = h('div', { class: 'cal-chosen', id: 'cal-chosen' });
  const matches = () => {
    const q = pin.value.trim().toLowerCase();
    if (!q) return [];
    return S.people.filter(p => !p.me && p.email && !chosen.some(c => c.email === p.email.toLowerCase())
      && [p.display, p.name, p.email, p.ou].some(x => String(x || '').toLowerCase().includes(q))).slice(0, 8);
  };
  const add = p => {
    const email = String(p.email || '').trim().toLowerCase();
    if (!email || chosen.some(c => c.email === email) || me.includes(email)) { pin.value = ''; drawSugg(); return; }
    const os = S.people.find(x => (x.email || '').toLowerCase() === email);
    chosen.push({ email, name: (os && os.display) || p.name || '', ou: os && os.ou, known: !!os });
    pin.value = ''; drawSugg(); drawChosen(); strip.refresh();
  };
  const drawSugg = () => {
    const list = matches(), q = pin.value.trim();
    const outside = EMAIL.test(q) && !S.people.some(p => (p.email || '').toLowerCase() === q.toLowerCase());
    sugg.replaceChildren(...list.map(p => h('a', { class: 'cal-sugg-item', 'data-email': p.email, onmousedown: ev => { ev.preventDefault(); add(p); } },
      dot(personStatus(p).s), h('b', {}, p.display), h('span', { class: 'dim' }, ` ${p.email} · ${ouLabel(p.ou)}`))),
      outside ? h('a', { class: 'cal-sugg-item', onmousedown: ev => { ev.preventDefault(); add({ email: q }); } }, `include ${q} (outside osada: an invitation by mail)`) : null);
    sugg.hidden = !list.length && !outside;
  };
  pin.addEventListener('input', drawSugg);
  pin.addEventListener('blur', () => setTimeout(() => { sugg.hidden = true; }, 150));
  pin.addEventListener('keydown', ev => {
    if (ev.key !== 'Enter') return;
    ev.preventDefault();
    const q = pin.value.trim();
    if (!q) return;
    // a group of the organisation: everyone in it
    const ou = S.people.filter(p => !p.me && p.email && String(p.ou || '').toLowerCase() === q.toLowerCase());
    if (ou.length) { for (const p of ou) add(p); return; }
    const first = matches()[0];
    if (first) add(first);
    else if (EMAIL.test(q)) add({ email: q });
    else status('nobody by that name, and not an address', 'bad');
  });
  const drawChosen = () => chips.replaceChildren(...chosen.map((p, i) => {
    const os = S.people.find(x => (x.email || '').toLowerCase() === p.email);
    return h('span', { class: 'cal-person', 'data-email': p.email, title: p.email }, os ? dot(personStatus(os).s) : null, p.name || p.email,
      h('span', { class: 'dim' }, p.known ? ` · ${ouLabel(p.ou)}` : ' · outside osada'),
      p.answer && ANSWER[p.answer] ? h('span', { class: `ans ${p.answer}`, title: ANSWER[p.answer][1] }, ` ${ANSWER[p.answer][0]}`) : null,
      h('a', { class: 'x', title: 'leave out', onclick: () => { chosen.splice(i, 1); drawChosen(); strip.refresh(); } }, ' ✕'));
  }));

  const strip = availStrip({
    people: () => [{ email: me[0] || '', name: 'you', known: true }, ...chosen.map(p => ({ email: p.email, name: p.name || p.email, known: p.known }))].filter(p => p.email),
    slot: () => { const s = slot(); return isNaN(s.t0) || isNaN(s.t1) ? null : s; },
    setStart: t => { start = new Date(t); if (allDay) { allDay = false; allBox.checked = false; dur = 3600e3; } setInputs(); strip.refresh(); },
    ignore: e && !fresh ? { t0: e.t0, t1: e.t1 } : null,
  });

  const allBox = check(allDay, v => {
    allDay = v;
    if (v) { start = dayStart(start); dur = 86400e3; if (!showTouched) { show = 'free'; showSel.value = 'free'; } }
    else { start.setHours(10, 0, 0, 0); dur = 3600e3; if (!showTouched) { show = 'busy'; showSel.value = 'busy'; } }
    setInputs(); strip.refresh();
  }, { id: 'cal-ev-allday' });
  const showSel = select(SHOW, show, v => { show = v; showTouched = true; }, { id: 'cal-ev-show' });
  const calSel = select(own.map(c => [c.key, c.name]), cal, v => { cal = v; }, { id: 'cal-ev-cal', disabled: mode === 'one' });
  setInputs(); drawRep(); drawChosen();

  const heading = { new: 'a new event', copy: 'a new event (a copy)', series: e && e.repeats ? 'the event: all of the series' : 'the event', one: 'the event: only this one' }[mode];
  const lab = (t, ...x) => h('label', { class: 'cal-row' }, t, ...x);
  const m = modal(heading, h('div', { class: 'stack' }, title,
    h('div', { class: 'cal-row' }, lab('', allBox, 'all day'), sDate, sTime, '–', eDate, eTime, h('span', { class: 'dim' }, allDay ? '' : MYTZ)),
    mode === 'one' ? null : h('div', { class: 'cal-row' }, 'repeat ', repSel), mode === 'one' ? null : repMore,
    h('div', { class: 'cal-row' }, lab('calendar ', calSel), lab('show as ', showSel), lab('', check(priv, v => { priv = v; }, { id: 'cal-ev-private' }), 'private'),
      lab('', select(REMIND.some(([v]) => v === remind) ? REMIND : [...REMIND, [remind, `${remind} minutes before`]], remind, v => { remind = v; }, { id: 'cal-ev-remind' }))),
    where, notes,
    mode === 'one' ? h('p', { class: 'dim' }, 'The people included stay as in the series.') : h('div', { class: 'cal-group' }, 'people'),
    mode === 'one' ? null : h('div', { class: 'cal-pin' }, pin, sugg), mode === 'one' ? null : chips,
    h('div', { class: 'cal-group' }, 'availability'), strip.el), [
    h('button', { type: 'button', onclick: () => m.close() }, 'cancel'),
    h('button', { type: 'button', class: 'primary', id: 'cal-ev-save', onclick: async () => {
      const t = title.value.trim();
      if (!t) { title.focus(); status('a title, please', 'bad'); return; }
      const sl = slot();
      if (!(sl.t1 > sl.t0)) { status('it ends before it starts', 'bad'); return; }
      const c = calOf(cal);
      const body = { calendar: c ? c.id : cal, title: t, all_day: allDay, show, private: priv, location: where.value, description: notes.value,
        alert_min: remind === '' ? null : +remind, time_zone: MYTZ };
      if (allDay) { body.start = `${sDate.value}T00:00:00`; body.duration = `P${Math.max(1, Math.round((sl.t1 - sl.t0) / 86400e3))}D`; }
      else { body.start = localIso(new Date(sl.t0)); body.duration = durOf(sl.t1 - sl.t0); }
      if (mode !== 'one') {
        body.repeat = freq ? { freq, interval: Math.max(1, +every.value || 1), by_day: freq === 'weekly' ? WD.filter(w => days.has(w)) : [],
          count: ends === 'count' ? Math.max(1, +count.value || 1) : null, until: ends === 'until' && until.value ? `${until.value}T23:59:59` : null } : null;
        body.people = chosen.map(p => ({ email: p.email, name: p.name || '' }));
      }
      if (mode === 'series') body.id = e.series;
      if (mode === 'one') { body.id = e.series; body.instance = e.recurrenceId; }
      try {
        await api('POST', '/api/pim/calendar/event', body);
        m.close();
        status(chosen.length && mode !== 'one' ? 'saved; the people included get the invitation' : 'saved', 'ok');
        reload();
      } catch (err) { status(err.message, 'bad'); }
    } }, 'save')], { cls: 'pickmodal cal-dialog' });
  title.focus();
  strip.refresh();
}
