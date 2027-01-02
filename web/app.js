// The selected account belongs to this page. Never infer it from a shared
// cookie or a mutable process-wide 'active account' during async operations.
const accountBase = location.pathname.match(/^\/a\/[a-f0-9]{32}(?=\/)/)?.[0] || '';
const SPACE_COLORS = ['#2563eb', '#2ea043', '#8957e5', '#c97a16', '#bf4b8a', '#0ea5e9', '#d97706'];
const HOUR_PX = 48;

function uiConfirm(title, message, label, fn, ...args) {
  openConfirmModal(title, message, label, () => {
    const f = window[fn];
    if (typeof f === 'function') return f(...args);
  });
}
function uiCopy(text, msg) {
  navigator.clipboard?.writeText(text);
  toast(msg);
}
function uiCopyInput(id, msg) {
  const el = document.getElementById(id);
  if (el) uiCopy(el.value, msg);
}
function uiRich(cmd, val) {
  if (val === undefined) document.execCommand(cmd);
  else document.execCommand(cmd, false, val);
  markDocDirty();
}
function uiHidePresenter() {
  document.getElementById('presenterOverlay')?.classList.add('hidden');
}
function uiHideChatPopup() {
  document.getElementById('chatNotifPopup')?.classList.add('hidden');
}
function uiOpenCommitFromRow(ev, oid) {
  if (!ev.target.closest('a')) {
    state.activeCommitOid = oid;
    state.activePrId = null;
    state.activeBlobPath = null;
    render();
  }
}
function uiRemoveChatAttachment(idx) {
  preserveDraftAndRender(() => { state.chatAttachments.splice(idx, 1); });
}
function uiRemoveThreadAttachment(idx) {
  preserveDraftAndRender(() => { state.threadAttachments.splice(idx, 1); });
}
function uiSelectChannel(id) {
  chooseDirect(null);
  state.channel = id;
  state.chatQuery = '';
  state.activeThreadId = null;
  state.threadDraft = '';
  state.threadAttachments = [];
  state.editingMsgId = null;
  render();
}
function uiSearchChat() {
  state.chatQuery = document.getElementById('chatSearchIn').value;
  render();
}
function uiClearChatSearch() {
  state.chatQuery = '';
  render();
}
function uiCancelTextEdit() {
  clearDocDirty();
  state.textFileEditing = false;
  render();
}
function uiSaveIssueTitle(id) {
  saveIssueField(id, 'title', document.getElementById('idTitle').value.trim());
}
function uiAddIssueTag(id) {
  toggleIssueTag(id, document.getElementById('idNewTag').value.trim(), true);
}
function uiSetCustomFieldFromInputs(id) {
  if (document.getElementById('cfKey').value.trim()===ISSUE_DUE) return toast('Use the due date control',true);
  setCustomField(id, document.getElementById('cfKey').value.trim(), document.getElementById('cfVal').value.trim());
}
function issueSearchState() {
  return state.issueView === 'kanban' ? state.board : state.issueFilter;
}
function uiIssueSearch() {
  issueSearchState().q = document.getElementById('iq').value;
  saveIssuePrefs();
  render();
}
function uiClearIssueSearch() {
  issueSearchState().q = '';
  saveIssuePrefs();
  render();
}
function uiIssueView(view) {
  state.issueView = view;
  saveIssuePrefs();
  render();
}
function uiFillInput(id, value) {
  if (value) document.getElementById(id).value = value;
}
function uiPreviewMd(value, path) {
  markDocDirty();
  document.getElementById('liveMdPreview').innerHTML = renderMarkdown(value, path);
}
function uiDeckTitle(value) {
  state.deckData[state.activeSlideIdx].title = value;
  markDocDirty();
  updateSlideStage();
}
function uiDeckBody(value) {
  state.deckData[state.activeSlideIdx].body = value;
  markDocDirty();
  updateSlideStage();
}
function uiThreadAlso(checked) {
  state.threadAlsoChannel = checked;
}
function uiGitBranch(value) {
  state.activeGitBranch = value;
  state.activeBlobPath = null;
  state.activeCommitOid = null;
  render();
}
function uiSelectSelf(el) { el.select(); }
function uiConfirmAction() {
  if (window._confirmAction) window._confirmAction();
}
function uiClearLastInvite() {
  window._lastCreatedInvite = null;
  render();
}
function uiOpenBlob(path) {
  state.activeBlobPath = path;
  state.gitBlobRaw = false;
  state.activeCommitOid = null;
  render();
}
function uiOpenReadme(name) {
  state.activeBlobPath = name;
  state.gitBlobRaw = false;
  render();
}
function uiClearBlob() {
  state.activeBlobPath = null;
  state.gitBlobRaw = false;
  render();
}
function uiClearCommit() {
  state.activeCommitOid = null;
  state.activePrId = null;
  render();
}
function uiOpenFolder(path) {
  state.activeFolder = path;
  render();
}
function uiOpenBranchTree(name) {
  state.activeGitBranch = name;
  state.activeRepoView = 'tree';
  state.activeRepoPath = '';
  state.activeBlobPath = null;
  render();
}
function uiBackToIssues() {
  state.activeIssueId = null;
  state.activeIssueKey = null;
  state.issueEditingDesc = false;
  state.issueEditingTitle = false;
  render();
}
function uiOpenPr(key) {
  state.activePrId = key;
  render();
}
function uiClearPr() {
  state.activePrId = null;
  render();
}
function uiOpenRepo(name) {
  state.activeRepo = name;
  state.activeGitBranch = '';
  state.activeRepoView = 'tree';
  state.activeRepoPath = '';
  state.activeCommitOid = null;
  state.activeBlobPath = null;
  state.gitBlobRaw = false;
  state.activePrId = null;
  render();
}
function uiCloseRepo() {
  state.activeRepo = null;
  state.activeRepoPath = '';
  state.activeCommitOid = null;
  state.activeBlobPath = null;
  state.activePrId = null;
  render();
}
function uiRepoPath(path) {
  state.activeRepoPath = path;
  state.activeBlobPath = null;
  render();
}
function uiRepoView(view) {
  state.activeRepoView = view;
  state.activePrId = null;
  if (view === 'commits') { state.activeCommitOid = null; state.activeBlobPath = null; }
  if (view === 'tree') { state.activeBlobPath = null; state.activeCommitOid = null; }
  render();
}
function uiSelectSlide(idx) {
  state.activeSlideIdx = idx;
  render();
}
function uiPresenterDelta(delta) {
  if (!state.deckData) return;
  state.activeSlideIdx = Math.max(0, Math.min(state.deckData.length - 1, state.activeSlideIdx + delta));
  window._drawPresenter();
}
function uiCalToday() {
  state.calDate = new Date();
  redrawCalendar();
}
function uiCalView(view) {
  state.calView = view;
  redrawCalendar();
}
function uiToggleBlobRaw() {
  state.gitBlobRaw = !state.gitBlobRaw;
  render();
}
function uiIssueEditDesc(on) {
  state.issueEditingDesc = on;
  render();
}
function uiIssueEditTitle(on) {
  state.issueEditingTitle = on;
  render();
}
function uiStartTextEdit() {
  state.textFileEditing = true;
  render();
}
function uiSaveMd() {
  saveLiveDocText(document.getElementById('liveMdEditor').value);
}
function uiSaveRich() {
  saveLiveDocText(sanitizeRichHtml(document.getElementById('richEd').innerHTML));
}
function uiSaveDeck() {
  saveLiveDocText(JSON.stringify(state.deckData));
}
function uiToggleFreezeHeader() {
  state.sheetMeta.freezeHeader = !state.sheetMeta.freezeHeader;
  window.markDocDirty?.();
  render();
}
function uiKanbanDragEnd(el) {
  el.classList.remove('dragging');
}
function uiDragOver(el) {
  el.classList.add('drag-over');
}
function uiDragLeave(el) {
  el.classList.remove('drag-over');
}
function uiFileDropOver() {
  document.getElementById('fileDropZone')?.classList.add('drag-over');
}
function uiFileDropLeave() {
  document.getElementById('fileDropZone')?.classList.remove('drag-over');
}
function uiFileDropUpload(ev) {
  handleFileDropUpload(ev, document.getElementById('fileDropZone'));
}
function uiSaveIssueAssignee(id, value) {
  saveIssueField(id, 'assignee', value || null);
}
function uiAcceptRef(idx) {
  acceptRefAc(idx);
}
function uiAcceptSheetAc(idx) {
  acceptSheetAc(idx);
}

function uiNoop() {}

let state = {
  me: null,
  teams: [],
  contacts: [],
  space: null,
  tab: 'chat',
  channel: 'general',
  activeThreadId: null,
  threadDraft: '',
  threadAttachments: [],
  threadAlsoChannel: false,
  editingMsgId: null,
  chatDraft: '',
  chatAttachments: [], // [{ path, name, is_image, size }]
  chatQuery: '',
  issueView: 'kanban', // 'kanban' | 'search'
  activeIssueId: null,
  activeIssueKey: null,
  issueEditingDesc: false,
  issueEditingTitle: false,
  issueFilter: { q: '' },
  selectedIssues: new Set(),
  spaceMembers: [],
  dragIssueId: null,
  calView: 'month',
  calDate: new Date(),
  disabledCalendars: new Set(),
  activeFolder: '',
  activeFile: null, // { path, mime_type, total_size, is_live_doc }
  mdViewMode: 'read', // 'read' | 'edit'
  textFileEditing: false,
  docDirty: false,
  docSavePending: null, // { space, path, kind, versionId, mimeType }
  sheetData: null,
  sheetMeta: null,
  deckData: null,
  activeSlideIdx: 0,
  activeRepo: null,
  activeGitBranch: '',
  activeRepoView: 'tree', // 'tree' | 'commits' | 'branches' | 'prs'
  activeRepoPath: '',
  activeCommitOid: null,
  activeBlobPath: null,
  gitBlobRaw: false,
  gitCommits: { key: '', items: [], total: 0, hasMore: false, loading: false },
  activePrId: null,
  allRefs: [], // [{ kind:'issue'|'pr', space_id, key, title, status, repo_name }]
  chatNotifications: [], // [{ id, space_id, channel_id, message_id, parent_message_id, author_id, snippet, is_ephemeral, timestamp_ms, unread }]
  _applyingHash: false,
  call: {
    active: false, teamId: null, room: null, sframeFp: '',
    localStream: null, peers: new Map(), micMuted: false, camOff: false,
  },
  ws: null,
};

async function api(path, opts = {}, base = accountBase) {
  const res = await fetch(base+path, {
    credentials: 'same-origin',
    headers: { 'Content-Type': 'application/json', ...(opts.headers || {}) },
    ...opts,
  });
  if (!res.ok) throw new Error(await res.text());
  const ct = res.headers.get('content-type') || '';
  return ct.includes('application/json') ? res.json() : res.text();
}

function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, c => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
  }[c]));
}

function spaceColor(sid) {
  let h = 0;
  for (let i = 0; i < sid.length; i++) h = (h * 31 + sid.charCodeAt(i)) >>> 0;
  return SPACE_COLORS[h % SPACE_COLORS.length];
}

function toast(msg, isErr = false) {
  const el = document.getElementById('toast');
  el.textContent = msg;
  el.style.borderColor = isErr ? 'var(--danger)' : 'var(--accent)';
  el.style.display = 'block';
  clearTimeout(window._toastTimer);
  window._toastTimer = setTimeout(() => { el.style.display = 'none'; }, 3400);
}

const LARGE_TRANSFER_BYTES = 256 * 1024;
const transferUi = {
  jobs: new Map(),
  nextId: 1,
  showTimer: null,
};

function formatTransferBytes(n) {
  if (!Number.isFinite(n) || n < 0) return '';
  if (n < 1024) return `${Math.round(n)} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KiB`;
  return `${(n / (1024 * 1024)).toFixed(1)} MiB`;
}

function renderTransferBar() {
  const bar = document.getElementById('transferBar');
  const label = document.getElementById('transferBarLabel');
  const fill = document.getElementById('transferBarFill');
  const meta = document.getElementById('transferBarMeta');
  if (!bar || !label || !fill || !meta) return;
  const jobs = Array.from(transferUi.jobs.values()).filter(job => job.visible);
  if (!jobs.length) {
    bar.classList.add('hidden');
    return;
  }
  const loaded = jobs.reduce((sum, job) => sum + (job.loaded || 0), 0);
  const total = jobs.reduce((sum, job) => sum + (job.total || 0), 0);
  const known = jobs.every(job => job.total > 0);
  const pct = known && total > 0 ? Math.max(0, Math.min(100, Math.round((loaded / total) * 100))) : 0;
  label.textContent = jobs.length === 1 ? jobs[0].label : `${jobs.length} file transfers`;
  fill.classList.toggle('indeterminate', !known);
  fill.style.width = known ? `${pct}%` : '';
  meta.textContent = known
    ? `${formatTransferBytes(loaded)} / ${formatTransferBytes(total)} · ${pct}%`
    : (loaded ? `${formatTransferBytes(loaded)} transferred` : 'Working…');
  bar.classList.remove('hidden');
}

function beginTransfer(label, total = 0) {
  const id = transferUi.nextId++;
  const job = {
    id,
    label,
    loaded: 0,
    total: Number(total) > 0 ? Number(total) : 0,
    visible: Number(total) >= LARGE_TRANSFER_BYTES,
    started: Date.now(),
  };
  transferUi.jobs.set(id, job);
  if (!job.visible) {
    clearTimeout(transferUi.showTimer);
    transferUi.showTimer = setTimeout(() => {
      const current = transferUi.jobs.get(id);
      if (!current) return;
      current.visible = true;
      renderTransferBar();
    }, 180);
  }
  renderTransferBar();
  return {
    update(loaded, nextTotal) {
      const current = transferUi.jobs.get(id);
      if (!current) return;
      current.loaded = Math.max(0, Number(loaded) || 0);
      if (Number(nextTotal) > 0) current.total = Number(nextTotal);
      if (current.total >= LARGE_TRANSFER_BYTES) current.visible = true;
      renderTransferBar();
    },
    setLabel(nextLabel) {
      const current = transferUi.jobs.get(id);
      if (!current) return;
      current.label = nextLabel;
      renderTransferBar();
    },
    end() {
      transferUi.jobs.delete(id);
      if (![...transferUi.jobs.values()].some(job => !job.visible)) clearTimeout(transferUi.showTimer);
      renderTransferBar();
    },
  };
}

async function downloadSpaceFile(spaceId, path, filename) {
  const name = filename || String(path || '').split('/').pop() || 'download';
  const transfer = beginTransfer(`Downloading ${name}`);
  try {
    const res = await fetch(`${accountBase}/api/spaces/${encodeURIComponent(spaceId)}/file_download?path=${encodeURIComponent(path)}`, {
      credentials: 'same-origin',
    });
    if (!res.ok) throw new Error(await res.text());
    const total = Number(res.headers.get('content-length')) || 0;
    transfer.update(0, total);
    const chunks = [];
    let loaded = 0;
    if (res.body?.getReader) {
      const reader = res.body.getReader();
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        chunks.push(value);
        loaded += value.byteLength;
        transfer.update(loaded, total);
      }
    } else {
      const buf = await res.arrayBuffer();
      chunks.push(new Uint8Array(buf));
      loaded = buf.byteLength;
      transfer.update(loaded, loaded);
    }
    const blob = new Blob(chunks);
    const objectUrl = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = objectUrl;
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(objectUrl), 1000);
  } finally {
    transfer.end();
  }
}

function uiDownloadFile(path) {
  downloadSpaceFile(state.space, path).catch(err => toast(err.message, true));
}

const OS_NOTIF_KEY = accountBase+'encollab.osNotifications';
const PII_DISMISS_KEY = 'encollab.gitPii';

function osNotificationsEnabled() {
  return localStorage.getItem(OS_NOTIF_KEY) !== '0';
}

function setOsNotificationsEnabled(enabled) {
  localStorage.setItem(OS_NOTIF_KEY, enabled ? '1' : '0');
}

async function ensureOsNotificationPermission() {
  if (!osNotificationsEnabled() || typeof Notification === 'undefined') return false;
  if (Notification.permission === 'granted') return true;
  if (Notification.permission === 'denied') return false;
  try {
    return (await Notification.requestPermission()) === 'granted';
  } catch (_) {
    return false;
  }
}

function showOsNotification(title, body, tag, onClick, background = false) {
  if ((!background && !osNotificationsEnabled()) || typeof Notification === 'undefined' || Notification.permission !== 'granted') return;
  try {
    const n = new Notification(title, { body, tag, silent: false });
    n.onclick = () => {
      window.focus();
      n.close();
      if (typeof onClick === 'function') onClick();
    };
  } catch (_) {}
}

function reminderSelectHtml(id, selected) {
  const value = selected == null ? 30 : Number(selected);
  const options = [
    [-1, 'No reminder'],
    [0, 'At start of event'],
    [5, '5 minutes before'],
    [10, '10 minutes before'],
    [15, '15 minutes before'],
    [30, '30 minutes before'],
    [60, '1 hour before'],
    [1440, '1 day before'],
  ];
  return `<select id="${id}">${options.map(([v, label]) =>
    `<option value="${v}" ${v === value ? 'selected' : ''}>${label}</option>`
  ).join('')}</select>`;
}

function resolveName(uid) {
  if (!uid) return 'Unassigned';
  if (uid === 'reminder') return 'Reminder';
  if (state.me && uid === state.me.user_id) return state.me.display_name + ' (you)';
  const c = state.contacts.find(x => x.user_id === uid);
  return c ? `${c.display_name} (${uid.slice(0, 10)}...)` : uid.slice(0, 14) + '...';
}

function spaceLabel(sid) {
  if (state.me && sid === state.me.user_id) return 'Personal (#/me)';
  const t = state.teams.find(x => x.team_id === sid);
  return t ? (t.name || sid.slice(0, 14) + '...') : sid.slice(0, 14) + '...';
}

function knownQuotaName(space, members) {
  const usable = name => name && name !== space && !String(name).endsWith('...');
  if (state.me && space === state.me.user_id && usable(state.me.display_name)) return state.me.display_name;
  const contact = (state.contacts || []).find(c => c.user_id === space);
  if (usable(contact?.display_name)) return contact.display_name;
  const team = (state.teams || []).find(t => t.team_id === space);
  if (usable(team?.name)) return team.name;
  const member = (members || []).find(m => m.user_id === space);
  const memberName = member?.display_name?.replace(/ \(you\)$/, '');
  if (usable(memberName)) return memberName;
  return '';
}

function writableSpaces() {
  const out = [{ id: state.me.user_id, label: 'Personal (#/me)' }];
  for (const t of state.teams) {
    if (t.role === 'write' || t.role === 'admin') {
      out.push({ id: t.team_id, label: t.name || t.team_id.slice(0, 14) + '...' });
    }
  }
  return out;
}

function sanitizeRichHtml(html) {
  const doc = new DOMParser().parseFromString(html || '', 'text/html');
  const allowed = new Set(['B', 'STRONG', 'I', 'EM', 'U', 'H1', 'H2', 'H3', 'H4', 'P', 'BR', 'UL', 'OL', 'LI', 'BLOCKQUOTE', 'CODE', 'PRE', 'DIV', 'SPAN', 'HR']);
  function clean(node) {
    for (const child of Array.from(node.childNodes)) {
      if (child.nodeType === Node.ELEMENT_NODE) {
        if (!allowed.has(child.tagName)) child.replaceWith(document.createTextNode(child.textContent || ''));
        else {
          for (const attr of Array.from(child.attributes)) child.removeAttribute(attr.name);
          clean(child);
        }
      }
    }
  }
  clean(doc.body);
  return doc.body.innerHTML;
}

// ============================================================================
// PATH RESOLUTION & MARKDOWN RENDERER (Same-folder images + universal links)
// ============================================================================

function dirOf(filePath) {
  const idx = (filePath || '').lastIndexOf('/');
  return idx >= 0 ? filePath.slice(0, idx) : '';
}

function safeDecodeUri(s) {
  try { return decodeURIComponent(s); } catch (_) { return s; }
}

function extractMdTarget(rawInner) {
  let t = String(rawInner || '').trim();
  const titleMatch = t.match(/^(.*?)\s+(?:"[^"]*"|'[^']*')$/);
  if (titleMatch) t = titleMatch[1].trim();
  if (t.startsWith('<') && t.endsWith('>')) t = t.slice(1, -1).trim();
  return t;
}

function resolveVaultPath(baseFilePath, relTarget) {
  const raw = relTarget.split('#')[0].split('?')[0].trim();
  const cleanTarget = safeDecodeUri(raw);
  if (!cleanTarget) return '';
  const baseDir = dirOf(baseFilePath);
  const combined = cleanTarget.startsWith('/')
    ? cleanTarget.slice(1)
    : (baseDir ? `${baseDir}/${cleanTarget}` : cleanTarget);
  const parts = [];
  for (const seg of combined.split('/')) {
    if (!seg || seg === '.') continue;
    if (seg === '..') parts.pop();
    else parts.push(seg);
  }
  return parts.join('/');
}

function resolveImageUrl(rawSrc, baseFilePath) {
  const src = rawSrc.trim();
  if (src.startsWith('#/')) {
    const rest = src.slice(2);
    const parts = rest.split('/');
    if (parts.length >= 3 && parts[1] === 'folder') {
      const sp = parts[0] === 'me' ? state.me.user_id : parts[0];
      const fpath = safeDecodeUri(parts.slice(2).join('/'));
      return `${accountBase}/api/spaces/${encodeURIComponent(sp)}/file_raw?path=${encodeURIComponent(fpath)}`;
    }
    return '';
  }
  if (/^(https?:|javascript:|data:|vbscript:)/i.test(src)) return '';
  const resolved = resolveVaultPath(baseFilePath, src);
  if (!resolved) return '';
  return `${accountBase}/api/spaces/${encodeURIComponent(state.space)}/file_raw?path=${encodeURIComponent(resolved)}`;
}

function renderInlineMd(text, baseFilePath) {
  const tokens = [];
  const stash = (html) => { tokens.push(html); return `\u0000TOK${tokens.length - 1}\u0000`; };

  let s = String(text || '');
  // 1. Inline code
  s = s.replace(/`([^`]+)`/g, (_, code) => stash(`<code class="mono">${esc(code)}</code>`));
  // A mention stores the stable ID, including when two people use the same name.
  s = s.replace(/@\[([^\]\n]{1,120})\]\(user:(u1[a-z0-9]+)\)/g, (_, label, uid) => {
    const me = state.me?.user_id === uid;
    const name = me ? state.me.display_name : state.contacts.find(c=>c.user_id===uid)?.display_name || label;
    return stash(`<span class="mention ${me?'me':''}" title="${esc(uid)}">@${esc(name)}</span>`);
  });
  // 2. Markdown images ![alt](src) — supports spaces and %20 in filenames
  s = s.replace(/!\[([^\]]*)\]\(([^)]+)\)/g, (_, alt, rawInner) => {
    const src = extractMdTarget(rawInner);
    const url = resolveImageUrl(src, baseFilePath);
    if (!url) return stash(esc(`![${alt}](${src})`));
    return stash(`<img class="md-img" src="${esc(url)}" alt="${esc(alt)}" loading="lazy" />`);
  });
  // 3. Markdown links [label](target) — supports spaces and %20 in filenames
  s = s.replace(/\[([^\]]+)\]\(([^)]+)\)/g, (_, label, rawInner) => {
    const t = extractMdTarget(rawInner);
    if (t.startsWith('#/')) {
      return stash(`<a href="${esc(t)}" data-nav="${esc(t)}">${esc(label)}</a>`);
    }
    if (/^https?:\/\//i.test(t)) {
      return stash(`<a href="${esc(t)}" target="_blank" rel="noopener noreferrer">${esc(label)}</a>`);
    }
    if (/^[a-z]+:/i.test(t)) return stash(esc(label)); // block javascript:/data:
    const resolved = resolveVaultPath(baseFilePath, t);
    return stash(`<a href="#" data-open-file="${esc(resolved)}">${esc(label)}</a>`);
  });
  // Escape remaining raw text
  s = esc(s);
  s = s.replace(/\*\*(.+?)\*\*/g, '<b>$1</b>');
  s = s.replace(/\*([^*]+)\*/g, '<i>$1</i>');
  // Bare universal links (#/...)
  s = s.replace(/(#\/(?:me|t1[a-z0-9]+)\/(?:folder|issue|chat|calendar|git|pr)\/[^\s<]+)/g,
    m => stash(`<a href="${esc(m)}" data-nav="${esc(m)}">${esc(m)}</a>`));
  // #PR-123 or PR-123 references
  s = s.replace(/(^|[\s(])(#?PR-\d+)\b/g, (full, pre, tok) => {
    const key = tok.startsWith('#') ? tok.slice(1) : tok;
    const hit = (state.allRefs || []).find(r => r.kind === 'pr' && r.key.toUpperCase() === key.toUpperCase());
    const sp = hit?.space_id || ((state.space && state.space.startsWith('t1')) ? state.space : null);
    if (!sp) return full;
    const href = `#/${sp}/pr/${key}`;
    return `${pre}${stash(`<a class="ref-pill" href="${esc(href)}" data-nav="${esc(href)}">${esc(tok)}</a>`)}`;
  });
  // #ENG-123 or ENG-123 issue references (resolves active team or cross-team via allRefs!)
  s = s.replace(/(^|[\s(])(#?[A-Z]{2,10}-\d+)\b/g, (full, pre, tok) => {
    const key = tok.startsWith('#') ? tok.slice(1) : tok;
    if (key.startsWith('PR-')) return full;
    const hit = (state.allRefs || []).find(r => r.kind === 'issue' && r.key.toUpperCase() === key.toUpperCase() && r.space_id === state.space)
      || (state.allRefs || []).find(r => r.kind === 'issue' && r.key.toUpperCase() === key.toUpperCase());
    const sp = hit?.space_id || ((state.space && state.space.startsWith('t1')) ? state.space : null);
    if (!sp) return full;
    const spHref = sp === state.me?.user_id ? 'me' : sp;
    const href = `#/${spHref}/issue/${key}`;
    return `${pre}${stash(`<a class="ref-pill" href="${esc(href)}" data-nav="${esc(href)}">${esc(tok)}</a>`)}`;
  });
  return s.replace(/\u0000TOK(\d+)\u0000/g, (_, idx) => tokens[Number(idx)]);
}

function splitMdTableRow(line) {
  let s = line.trim();
  if (s.startsWith('|')) s = s.slice(1);
  if (s.endsWith('|') && !s.endsWith('\\|')) s = s.slice(0, -1);
  const cells = [];
  let cur = '';
  for (let i = 0; i < s.length; i++) {
    if (s[i] === '\\' && s[i + 1] === '|') {
      cur += '|';
      i++;
    } else if (s[i] === '|') {
      cells.push(cur.trim());
      cur = '';
    } else {
      cur += s[i];
    }
  }
  cells.push(cur.trim());
  return cells;
}

function parseMdTableSep(line) {
  if (!line || !line.includes('|') && !line.trim().match(/^:?-{3,}:?$/)) return null;
  const cells = splitMdTableRow(line);
  if (!cells.length) return null;
  const aligns = [];
  for (const c of cells) {
    const m = c.match(/^(:?)-{3,}(:?)$/);
    if (!m) return null;
    if (m[1] && m[2]) aligns.push('center');
    else if (m[2]) aligns.push('right');
    else aligns.push('left');
  }
  return aligns;
}

function renderMarkdown(md, baseFilePath = state.activeFile?.path || '') {
  const lines = String(md || '').replace(/\r\n/g, '\n').split('\n');
  let html = '';
  let inCode = false, codeBuf = [];
  let listTag = null;
  const closeList = () => { if (listTag) { html += `</${listTag}>`; listTag = null; } };

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.trim().startsWith('```')) {
      closeList();
      if (!inCode) { inCode = true; codeBuf = []; }
      else { html += `<pre><code>${esc(codeBuf.join('\n'))}</code></pre>`; inCode = false; }
      continue;
    }
    if (inCode) { codeBuf.push(line); continue; }
    if (!line.trim()) { closeList(); continue; }
    if (/^---+$/.test(line.trim())) { closeList(); html += '<hr/>'; continue; }
    // GFM pipe table: header row followed by separator row (e.g. | --- | ---: |)
    if (line.includes('|') && i + 1 < lines.length) {
      const aligns = parseMdTableSep(lines[i + 1]);
      if (aligns) {
        const headers = splitMdTableRow(line);
        if (headers.length === aligns.length || headers.length >= 1) {
          closeList();
          const colCount = aligns.length;
          html += '<div class="md-table-wrap"><table class="md-table"><thead><tr>';
          for (let c = 0; c < colCount; c++) {
            const al = aligns[c] || 'left';
            html += `<th data-ui-ta="${al}">${renderInlineMd(headers[c] ?? '', baseFilePath)}</th>`;
          }
          html += '</tr></thead><tbody>';
          i += 2;
          while (i < lines.length && lines[i].trim() && lines[i].includes('|')) {
            const rowCells = splitMdTableRow(lines[i]);
            html += '<tr>';
            for (let c = 0; c < colCount; c++) {
              const al = aligns[c] || 'left';
              html += `<td data-ui-ta="${al}">${renderInlineMd(rowCells[c] ?? '', baseFilePath)}</td>`;
            }
            html += '</tr>';
            i++;
          }
          i -= 1; // loop increment advances past last table row
          html += '</tbody></table></div>';
          continue;
        }
      }
    }
    const hm = line.match(/^(#{1,4})\s+(.+)$/);
    if (hm) {
      closeList();
      const lvl = hm[1].length;
      html += `<h${lvl}>${renderInlineMd(hm[2], baseFilePath)}</h${lvl}>`;
      continue;
    }
    if (line.startsWith('> ')) {
      closeList();
      html += `<blockquote>${renderInlineMd(line.slice(2), baseFilePath)}</blockquote>`;
      continue;
    }
    const ul = line.match(/^[-*]\s+(.+)$/);
    if (ul) {
      if (listTag !== 'ul') { closeList(); listTag = 'ul'; html += '<ul>'; }
      html += `<li>${renderInlineMd(ul[1], baseFilePath)}</li>`;
      continue;
    }
    const ol = line.match(/^\d+\.\s+(.+)$/);
    if (ol) {
      if (listTag !== 'ol') { closeList(); listTag = 'ol'; html += '<ol>'; }
      html += `<li>${renderInlineMd(ol[1], baseFilePath)}</li>`;
      continue;
    }
    closeList();
    html += `<p class="u-c1fafc23">${renderInlineMd(line, baseFilePath)}</p>`;
  }
  closeList();
  if (inCode) html += `<pre><code>${esc(codeBuf.join('\n'))}</code></pre>`;
  return html;
}

document.addEventListener('click', (ev) => {
  const navEl = ev.target.closest('[data-nav]');
  if (navEl) {
    if (ev.ctrlKey || ev.metaKey || ev.shiftKey || ev.altKey || ev.button !== 0) return;
    ev.preventDefault();
    handleHashNav(navEl.dataset.nav);
    return;
  }
  const openEl = ev.target.closest('[data-open-file]');
  if (openEl) { ev.preventDefault(); openWorkspaceFile(openEl.dataset.openFile); return; }
  if (ev.target.classList?.contains('md-img') && ev.target.tagName === 'IMG') {
    openModal(`
      <div class="row u-row-between u-mb-10">
        <b>${esc(ev.target.alt || 'Image')}</b>
        <button class="sm" data-ui-click="[&quot;closeModal&quot;]">✕</button>
      </div>
      <div class="u-center"><img src="${esc(ev.target.src)}" class="u-img-preview" /></div>`);
  }
});

function computeCurrentHash() {
  if (!state.me) return '';
  if (state.tab === 'admin') return '#/admin';
  const sp = state.space === state.me.user_id ? 'me' : state.space;
  if (state.tab === 'chat') {
    const route = state.dm ? '#/me/chat/'+directChannel(state.dm) : `#/${sp}/chat/${encodeURIComponent(state.channel || 'general')}`;
    return navigator.userAgent.includes(' EncollabAndroid/') && state.activeThreadId
      ? `${route}/thread/${encodeURIComponent(state.activeThreadId)}` : route;
  }
  if (state.tab === 'issues') {
    if (state.activeIssueId) {
      const ref = (state.allRefs || []).find(r => r.kind === 'issue' && r.id === state.activeIssueId);
      const key = state.activeIssueKey || ref?.key || state.activeIssueId;
      return `#/${sp}/issue/${encodeURIComponent(key)}`;
    }
    return state.issueView === 'search' ? `#/${sp}/issues/search` : `#/${sp}/issues`;
  }
  if (state.tab === 'calendar') return `#/all/calendar/${state.calView}`;
  if (['activity','search','manage'].includes(state.tab)) return '#/all/'+state.tab;
  if (state.tab === 'files') {
    const p = state.activeFile ? state.activeFile.path : state.activeFolder;
    return p ? `#/${sp}/folder/${encodeURIComponent(p)}` : `#/${sp}/folder`;
  }
  if (state.tab === 'git') {
    if (!state.activeRepo) return `#/${sp}/git`;
    if (state.activeRepoView === 'prs' && state.activePrId) {
      const pr = (state.allRefs || []).find(r => r.kind === 'pr' && r.space_id === state.space && (r.key === state.activePrId || r.id === state.activePrId));
      return `#/${sp}/pr/${encodeURIComponent(pr ? pr.key : state.activePrId)}`;
    }
    if (state.activeRepoView === 'commits' && state.activeCommitOid) return `#/${sp}/git/${encodeURIComponent(state.activeRepo)}/commit/${state.activeCommitOid}`;
    if (state.activeRepoView === 'tree' && state.activeBlobPath) return `#/${sp}/git/${encodeURIComponent(state.activeRepo)}/blob/${encodeURIComponent(state.activeGitBranch || 'HEAD')}/${encodeURIComponent(state.activeBlobPath)}`;
    if (state.activeRepoView === 'prs') return `#/${sp}/git/${encodeURIComponent(state.activeRepo)}/prs`;
    if (state.activeRepoView === 'branches') return `#/${sp}/git/${encodeURIComponent(state.activeRepo)}/branches`;
    if (state.activeRepoView === 'commits') return `#/${sp}/git/${encodeURIComponent(state.activeRepo)}/commits/${encodeURIComponent(state.activeGitBranch || 'HEAD')}`;
    const tp = state.activeRepoPath ? `/${encodeURIComponent(state.activeRepoPath)}` : '';
    return `#/${sp}/git/${encodeURIComponent(state.activeRepo)}/tree/${encodeURIComponent(state.activeGitBranch || 'HEAD')}${tp}`;
  }
  if (state.tab === 'contacts') return `#/${sp}/contacts`;
  if (state.tab === 'storage') return `#/${sp}/storage`;
  if (state.tab === 'security') return `#/${sp}/security`;
  return `#/${sp}/chat/general`;
}

function syncHashFromState() {
  if (state._applyingHash || !state.me) return;
  const target = computeCurrentHash();
  if (target && window.location.hash !== target) {
    history.pushState(null, '', target);
  }
}

async function applyHashRoute(href) {
  if (!href || !href.startsWith('#/') || !state.me) {
    await render();
    return;
  }
  state._applyingHash = true;
  try {
    const rest = href.slice(2);
    if (rest === 'admin' && state.me.server_role === 'owner') {
      state.tab = 'admin';
      await render();
      return;
    }
    const parts = rest.split('/');
    if (parts.length < 2) { await render(); return; }
    if (parts[0]==='all' && ['activity','search','manage','calendar'].includes(parts[1])) {
      state.tab = parts[1];
      if (state.tab==='calendar' && ['month','week','agenda'].includes(parts[2])) state.calView=parts[2];
      return await render();
    }
    const targetSpace = parts[0] === 'me' ? state.me.user_id : parts[0];
    if (targetSpace !== state.space) {
      state.space = targetSpace;
      loadIssuePrefs();
    }
    const kind = parts[1];
    if (kind === 'chat') {
      state.tab = 'chat';
      const dm = parts[0] === 'me' && /^dm-u1[a-z0-9]+$/.test(parts[2] || '');
      chooseDirect(dm ? parts[2].slice(3) : null);
      if (!dm && parts[2]) state.channel = safeDecodeUri(parts[2]);
      state.activeThreadId = parts[3] === 'thread' && parts[4] ? safeDecodeUri(parts[4]) : null;
      state.chatQuery = '';
      markChannelNotifsRead(state.space, state.channel, state.activeThreadId);
      await render();
    } else if (kind === 'issues') {
      state.tab = 'issues';
      state.activeIssueId = null;
      state.activeIssueKey = null;
      state.issueEditingDesc = false;
      state.issueEditingTitle = false;
      state.issueView = parts[2] === 'search' ? 'search' : 'kanban';
      await render();
    } else if (kind === 'issue' && parts[2]) {
      const keyOrId = safeDecodeUri(parts[2]);
      state.tab = 'issues';
      const issues = await api(`/api/spaces/${encodeURIComponent(state.space)}/issues`);
      const found = issues.find(i => i.issue_id === keyOrId || i.issue_key.toUpperCase() === keyOrId.toUpperCase());
      if (found) {
        state.activeIssueId = found.issue_id;
        state.activeIssueKey = found.issue_key;
        state.issueEditingDesc = false;
        state.issueEditingTitle = false;
      } else {
        state.activeIssueId = null;
        toast(`Issue ${keyOrId} not found`, true);
      }
      await render();
    } else if (kind === 'calendar') {
      state.tab = 'calendar';
      if (parts[2] === 'week' || parts[2] === 'month') {
        state.calView = parts[2];
        await render();
      } else if (parts[2]) {
        const evId = safeDecodeUri(parts[2]);
        const evs = await api('/api/calendar/merged').catch(() => []);
        const ev = evs.find(x => x.event_id === evId && x.space_id === state.space);
        if (ev) state.calDate = new Date(ev.start_ms);
        await render();
        if (ev) openCalEventDetail(eventKey(ev));
      } else {
        await render();
      }
    } else if (kind === 'folder') {
      state.tab = 'files';
      const targetPath = parts.slice(2).map(safeDecodeUri).join('/');
      if (!targetPath) {
        state.activeFolder = '';
        state.activeFile = null;
        await render();
      } else {
        const files = await api(`/api/spaces/${encodeURIComponent(state.space)}/files`);
        const exact = files.find(f => f.path === targetPath);
        if (exact) {
          state.activeFolder = dirOf(exact.path);
          state.activeFile = exact;
          state.sheetMeta = null;
          state.textFileEditing = false;
          state.activeSlideIdx = 0;
        } else {
          state.activeFile = null;
          state.activeFolder = targetPath;
        }
        await render();
      }
    } else if (kind === 'pr' && parts[2]) {
      const keyOrId = safeDecodeUri(parts[2]);
      const prs = await api(`/api/spaces/${encodeURIComponent(state.space)}/prs`);
      const found = prs.find(p => p.pr_id === keyOrId || p.pr_key.toUpperCase() === keyOrId.toUpperCase());
      state.tab = 'git';
      if (found) {
        state.activeRepo = found.repo_name;
        state.activeRepoView = 'prs';
        state.activePrId = found.pr_key;
        state.activeCommitOid = null;
        state.activeBlobPath = null;
      }
      await render();
    } else if (kind === 'git') {
      state.tab = 'git';
      state.activePrId = null;
      state.activeCommitOid = null;
      state.activeBlobPath = null;
      if (!parts[2]) {
        state.activeRepo = null;
      } else {
        state.activeRepo = safeDecodeUri(parts[2]);
        const sub = parts[3] || 'tree';
        if (sub === 'prs') state.activeRepoView = 'prs';
        else if (sub === 'branches') state.activeRepoView = 'branches';
        else if (sub === 'commits') {
          state.activeRepoView = 'commits';
          if (parts[4] && parts[4] !== 'HEAD') state.activeGitBranch = safeDecodeUri(parts[4]);
        } else if (sub === 'commit' && parts[4]) {
          state.activeRepoView = 'commits';
          state.activeCommitOid = parts[4];
        } else if (sub === 'blob' && parts[4]) {
          state.activeRepoView = 'tree';
          state.activeGitBranch = safeDecodeUri(parts[4]);
          state.activeBlobPath = parts.slice(5).map(safeDecodeUri).join('/');
          state.activeRepoPath = dirOf(state.activeBlobPath);
        } else if (sub === 'tree') {
          state.activeRepoView = 'tree';
          if (parts[4] && parts[4] !== 'HEAD') state.activeGitBranch = safeDecodeUri(parts[4]);
          state.activeRepoPath = parts.slice(5).map(safeDecodeUri).join('/');
        }
      }
      await render();
    } else if (kind === 'contacts' || kind === 'security' || kind === 'storage') {
      state.tab = kind;
      await render();
    } else {
      await render();
    }
  } finally {
    state._applyingHash = false;
  }
}

async function handleHashNav(href) {
  if (!(await flushPendingDocSave())) return;
  if (window.location.hash !== href) history.pushState(null, '', href);
  applyHashRoute(href);
}
window.addEventListener('hashchange', () => applyHashRoute(window.location.hash));

async function openWorkspaceFile(path) {
  try {
    const files = await api(`/api/spaces/${encodeURIComponent(state.space)}/files`);
    const found = files.find(f => f.path === path);
    if (!found) {
      toast(`File not found: ${path}`, true);
      return;
    }
    state.tab = 'files';
    state.activeFolder = dirOf(found.path);
    state.activeFile = found;
    state.sheetMeta = null;
    state.textFileEditing = false;
    state.activeSlideIdx = 0;
    render();
  } catch (e) { toast(e.message, true); }
}

// ============================================================================
// MODALS & CONFIRMATION DIALOGS (Zero browser prompt / confirm / alert)
// ============================================================================

function openModal(html) {
  const body = document.getElementById('modalBody');
  body.innerHTML = html;
  document.getElementById('modalBackdrop').classList.remove('hidden');
  const focusEl = body.querySelector('[autofocus]') || body.querySelector('input:not([type=hidden]):not([type=file]), select');
  if (focusEl) setTimeout(() => focusEl.focus(), 0);
}
document.addEventListener('keydown', (ev) => {
  if (ev.key !== 'Enter' || ev.isComposing) return;
  const backdrop = document.getElementById('modalBackdrop');
  if (!backdrop || backdrop.classList.contains('hidden')) return;
  const body = document.getElementById('modalBody');
  if (!body || !body.contains(ev.target)) return;
  if (refAcState?.matches?.length) return;
  const el = ev.target;
  if (!el || el.tagName !== 'INPUT' || el.type === 'file' || el.type === 'checkbox' || el.type === 'radio') return;
  if (el.dataset.enterCustom) return;
  const submitBtn = body.querySelector('button.primary, button.danger');
  if (submitBtn) {
    ev.preventDefault();
    submitBtn.click();
  }
});
function closeModal() {
  document.getElementById('modalBackdrop').classList.add('hidden');
  window._confirmAction = null;
  if (window.location.hash.includes('/issue/')) syncHashFromState();
}
function openConfirmModal(title, message, confirmLabel, onConfirm) {
  window._confirmAction = async () => {
    closeModal();
    await onConfirm();
  };
  openModal(`
    <h3>${esc(title)}</h3>
    <p class="muted u-d6758a1e">${esc(message)}</p>
    <div class="row">
      <button class="danger" data-ui-click="[&quot;uiConfirmAction&quot;]">${esc(confirmLabel)}</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}

let localConnectedOnce = false;
let loadingView = null;
let currentView = {};
let updatingView = Promise.resolve();

function connectLocalWs() {
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const ws = new WebSocket(`${proto}//${window.location.host}${accountBase}/api/ws`);
  state.ws = ws;
  ws.onopen = () => {
    if (localConnectedOnce) {
      refreshAccounts().catch(console.warn);
      refreshAllRefs();
      if (!state.docDirty && !state.editingMsgId) render();
    }
    localConnectedOnce = true;
    profileCache.clear();
    hydrateProfiles(document);
    syncDirectHeads().catch(()=>{});
    document.getElementById('outboxStatus').hidden = true;
  };
  ws.onclose = () => {
    directReady = false; ++directGeneration;
    setTimeout(connectLocalWs, 1800);
  };
  ws.onmessage = async (ev) => {
    try {
      const msg = JSON.parse(ev.data);
      if (typeof msg.payload === 'string') msg.payload = JSON.parse(msg.payload);
      if (msg.kind === 'outbox') {
        const status = document.getElementById('outboxStatus');
        status.hidden = !msg.payload;
        status.textContent = msg.payload + (msg.attention ? ' pending · check client log' : ' pending sync · saved locally');
        status.style.color = 'var(--warn)';
        return;
      }
      if (msg.kind === 'locked') { state.docDirty = false; location.reload(); return; }
      if (msg.kind === 'space_change' || msg.kind === 'chat_message') {
        const data = msg.payload;
        if (msg.kind === 'space_change' || data.type === 'message' || data.type === 'ephemeral') {
          if (msg.kind === 'chat_message') handleIncomingChatNotification(msg.space_id, data);
          if (data.notification_only) return;
          const change = [msg.space_id, data];
          if (loadingView) loadingView.push(change);
          else await enqueueChange(change);
          return;
        }
      }
      if (msg.kind === 'webrtc_signal' && msg.payload) {
        await handleInboundWebRtcSignal(msg.space_id, msg.payload);
        return;
      }
      if (msg.kind === 'doc_presence' && msg.payload) {
        handleRemoteDocPresence(msg.space_id, msg.payload);
        return;
      }
      if (msg.kind === 'contacts_changed') {
        state.contacts = await api('/api/contacts');
        updateContactsNavBadge();
        memberLists.clear();
        refreshDirectList();
        if (state.tab === 'contacts') await render();
        return;
      }
      if (msg.kind === 'direct_sent') {
        const peer = msg.space_id;
        const h = directHistory.get(peer);
        const {local, row} = msg.payload;
        if (h) {
          ++h.revision;
          h.cached.delete(local);
          h.cached.set(row.id, row);
          for (const item of h.cached.values()) {
            if (item.action?.target === local) item.action.target = row.id;
          }
          if (state.dm === peer && state.activeThreadId === 'dm-'+local) state.activeThreadId = 'dm-'+row.id;
        }
        await acceptDirect(peer,msg.payload);
        if (h) await refreshChatView(peer);
        return;
      }
      if (msg.kind === 'direct_offline') { directReady=false; ++directGeneration; return; }
      if (msg.kind === 'direct_resync') {
        profileCache.clear();
        hydrateProfiles(document);
        await syncDirectHeads();
        if (state.tab !== 'chat' || !state.dm) return;
      }
      if (msg.kind === 'profile_changed' && msg.payload) {
        const row = msg.payload;
        const uid = msg.space_id;
        if ((profileCache.get(uid)?.id || 0) >= row.id) return;
        profileCache.set(uid, {id:row.id, at:Date.now(), value:Promise.resolve(row)});
        for (const avatar of document.querySelectorAll('[data-profile], #myAvatar')) {
          if ((avatar.dataset.profile || state.me.user_id) === uid) paintProfile(avatar,row).catch(()=>{});
        }
        const status = document.getElementById('dmStatus');
        if (status && state.dm === uid) status.textContent = row.text;
        return;
      }
      if ((msg.kind === 'direct_changed' || msg.kind === 'chat_message') && msg.payload) {
        const data = msg.payload;
        if (data.direct_peer && data.row) {
          if (msg.kind === 'chat_message') handleIncomingChatNotification(msg.space_id, data);
          await acceptDirect(data.direct_peer, data);
          return;
        }
      }
      if (msg.kind === 'profile_changed') {
        profileCache.delete(msg.space_id);
        hydrateProfiles(document);
        return;
      }
      if (msg.kind === 'direct_changed') {
        await syncDirectHeads();
        if (state.tab !== 'chat' || state.dm !== msg.space_id) return;
      }
      if (msg.kind === 'chat_message' && msg.payload) {
        const data = msg.payload;
        handleIncomingChatNotification(msg.space_id, data);
        if (data.direct_peer) {
          const id = Number(data.message_id.slice(3));
          const prev = directHeads.get(data.direct_peer);
          directHeads.set(data.direct_peer,{incoming:Math.max(id,prev?.incoming||0),last:Math.max(id,prev?.last||0)});
          refreshDirectList();
          if (state.tab !== 'chat' || state.dm !== data.direct_peer) return;
        }
      }
      if (['calendar_reminder','issue_due'].includes(msg.kind) && msg.payload) {
        handleReminder(msg.space_id, msg.payload);
        return;
      }
      if (msg.kind === 'alert') {
        showOsNotification('encollab security alert', 'A security alert was recorded.', `alert:${msg.space_id}`);
      }
      if (msg.kind === 'team_revoked' || msg.kind === 'membership_changed') memberLists.delete(msg.space_id);
      if (msg.kind === 'team_revoked') {
        toast(`Access revoked for team ${msg.space_id}`, true);
        showOsNotification('Removed from team', `Access revoked for team ${spaceLabel(msg.space_id)}`, `revoke:${msg.space_id}`);
        if (state.call.active && state.call.teamId === msg.space_id) hangupCall();
        await refreshSpaces();
      } else if (msg.kind === 'membership_changed' || msg.kind === 'inbox') {
        const prevTeams = new Set(state.teams.map(t => t.team_id));
        await refreshSpaces();
        if (msg.kind === 'membership_changed') {
          const added = state.teams.find(t => t.team_id === msg.space_id && !prevTeams.has(t.team_id));
          if (added) {
            toast(`Added to team ${added.name || added.team_id}`);
            showOsNotification('Added to team', added.name || added.team_id, `team:${added.team_id}`);
          }
        } else if (msg.kind === 'inbox') {
          handleIncomingInboxNotification();
        }
      } else if (msg.kind === 'event' && state.teams.some(t => !t.name && t.team_id === msg.space_id)) {
        await refreshSpaces();
      }
      if (['event','membership_changed','team_revoked'].includes(msg.kind)) refreshAllRefs();
      const activeEl = document.activeElement;
      const activeId = activeEl?.id || '';
      const activeTag = activeEl?.tagName;
      const isEditing = activeTag === 'TEXTAREA' || activeTag === 'INPUT' || activeEl?.isContentEditable;
      if (state.tab === 'chat' && !state.editingMsgId && (activeId === 'chatIn' || activeId === 'threadIn' || !isEditing) && !state.call.active) {
        const focused = activeId === 'chatIn' || activeId === 'threadIn';
        const pos = focused ? activeEl.selectionStart : 0;
        await render();
        const input = focused && document.getElementById(activeId);
        if (input) { input.focus(); input.setSelectionRange(pos,pos); }
      } else if (!isEditing && !state.call.active && !state.activeFile) {
        render();
      }
    } catch (_) {}
  };
}

function handleIncomingChatNotification(spaceId, data) {
  if (!data || (state.me && data.author_id === state.me.user_id)) return;
  const viewingSameSpace = state.tab === 'chat' && state.space === spaceId;
  const viewingSameChan = data.direct_peer ? state.tab === 'chat' && state.dm === data.direct_peer
    : !state.dm && viewingSameSpace && state.channel === data.channel_id;
  const viewingSameThread = !data.parent_message_id || (viewingSameChan && state.activeThreadId === data.parent_message_id);
  const activelyReading = !document.hidden && viewingSameChan && (data.is_ephemeral || viewingSameThread);
  if (activelyReading) {
    if (data.row?.action?.kind === 'react') toast(resolveName(data.author_id)+' · '+data.snippet);
    return;
  }

  const notif = {
    id: data.message_id || `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    space_id: spaceId,
    direct_peer: data.direct_peer,
    channel_id: data.channel_id || 'general',
    message_id: data.message_id || null,
    parent_message_id: data.parent_message_id || null,
    author_id: data.author_id || '',
    snippet: data.snippet || '',
    is_ephemeral: !!data.is_ephemeral,
    timestamp_ms: data.timestamp_ms || Date.now(),
    unread: true,
  };
  state.chatNotifications.unshift(notif);
  if (state.chatNotifications.length > 30) state.chatNotifications.length = 30;
  updateChatNotifBadges(true);
  showChatNotifPopup(notif);
  const who = resolveName(notif.author_id);
  const kind = notif.is_ephemeral ? 'Ephemeral message' : 'New message';
  showOsNotification(`${notif.direct_peer?'Direct message':kind} from ${who}`,
    notif.direct_peer ? notif.snippet : `${spaceLabel(notif.space_id)} · #${notif.channel_id}: ${notif.snippet}`,
    `chat:${notif.id}`, () => openChatNotification(notif.id));
}

function handleReminder(spaceId, data) {
  if (!data) return;
  const body = data.body || `Reminder: ${data.title || 'Calendar event'}`;
  const notif = {
    id: `reminder-${spaceId}-${data.issue_id || data.event_id || Date.now()}-${data.occurrence_start_ms || Date.now()}`,
    space_id: spaceId,
    channel_id: 'general',
    message_id: null,
    parent_message_id: null,
    author_id: 'reminder',
    snippet: body,
    is_ephemeral: !data.issue_id,
    is_reminder: true,
    issue_id: data.issue_id,
    event_id: data.event_id || null,
    timestamp_ms: Date.now(),
    unread: true,
  };
  state.chatNotifications.unshift(notif);
  if (state.chatNotifications.length > 30) state.chatNotifications.length = 30;
  updateChatNotifBadges(true);
  showChatNotifPopup(notif);
  showOsNotification(data.title || 'Calendar reminder', body, notif.id, ()=>openChatNotification(notif.id));
  toast(body);
}

function setNotifCount(el, count) {
  if (!el) return;
  el.textContent = count > 99 ? '99+' : String(count);
  el.classList.toggle('hidden-inline', count <= 0);
}

function pendingContactRequests() {
  if (!state.me) return [];
  return (state.contacts || []).filter(c => !c.accepted && c.user_id !== state.me.user_id);
}

function updateContactsNavBadge() {
  setNotifCount(document.getElementById('contactsNavBadge'), pendingContactRequests().length);
}

function updateChatNotifBadges(pulse = false) {
  const unread = state.chatNotifications.filter(n => n.unread).length;
  const btn = document.getElementById('chatNotifBtn');
  const cnt = document.getElementById('chatNotifCount');
  const navB = document.getElementById('chatNavBadge');
  setNotifCount(cnt, unread);
  setNotifCount(navB, unread);
  if (btn) {
    btn.classList.toggle('has-unread', unread > 0);
    if (pulse) {
      btn.classList.remove('pulse');
      void btn.offsetWidth;
      btn.classList.add('pulse');
    }
  }
  const pop = document.getElementById('chatNotifPopover');
  if (pop && !pop.classList.contains('hidden')) renderChatNotifPopover();
}

async function openContactsPage() {
  if (!(await flushPendingDocSave())) return;
  const popup = document.getElementById('chatNotifPopup');
  if (popup) popup.classList.add('hidden');
  popHideNotifs();
  state.tab = 'contacts';
  closeNav();
  await render();
}

function handleIncomingInboxNotification() {
  updateContactsNavBadge();
  const pending = pendingContactRequests();
  const latest = pending.slice().sort((a, b) => (b.updated_at_ms || 0) - (a.updated_at_ms || 0))[0];
  const title = pending.length ? 'New contact request' : 'New sealed message';
  const body = latest
    ? `${latest.display_name} sent a contact request.`
    : 'A contact request or sealed note arrived.';
  showOsNotification(title, body, 'inbox', () => { openContactsPage(); });
  showInboxNotifPopup(title, body);
}

function showInboxNotifPopup(title, body) {
  const el = document.getElementById('chatNotifPopup');
  if (!el) return;
  el.innerHTML = `
    <div class="row u-row-between u-mb-4">
      <div class="row u-minw-0">
        <span>🔔</span>
        <b class="u-ellipsis">${esc(title)}</b>
      </div>
      <button class="sm u-pad-xs" data-ui-click="[&quot;uiHideChatPopup&quot;]" data-ui-stop="1">×</button>
    </div>
    <div class="muted u-fs-11-5">Contacts &amp; Teams</div>
    <div class="u-fs-12-5 u-ellipsis">${esc(body)}</div>`;
  el.onclick = (ev) => {
    if (ev.target.closest('[data-ui-stop]')) return;
    el.classList.add('hidden');
    openContactsPage();
  };
  el.classList.remove('hidden');
  clearTimeout(window._chatNotifPopupTimer);
  window._chatNotifPopupTimer = setTimeout(() => {
    if (el) el.classList.add('hidden');
  }, 7000);
}

function showChatNotifPopup(notif) {
  const el = document.getElementById('chatNotifPopup');
  if (!el) return;
  const who = resolveName(notif.author_id);
  const sp = spaceLabel(notif.space_id);
  el.innerHTML = `
    <div class="row u-row-between u-mb-4">
      <div class="row u-minw-0">
        <span>🔔</span>
        <b class="u-ellipsis">${esc(who)}</b>
        ${notif.is_ephemeral ? '<span class="pill warn">Ephemeral</span>' : ''}
      </div>
      <button class="sm u-pad-xs" data-ui-click="[&quot;uiHideChatPopup&quot;]" data-ui-stop="1">×</button>
    </div>
    <div class="muted u-fs-11-5">${notif.issue_id?esc(sp)+' · Issues':notif.direct_peer?'Direct message':esc(sp)+' · #'+esc(notif.channel_id)}${notif.parent_message_id ? ' (thread)' : ''}</div>
    <div class="u-fs-12-5 u-ellipsis">${esc(notif.snippet)}</div>`;
  el.onclick = () => {
    el.classList.add('hidden');
    openChatNotification(notif.id);
  };
  el.classList.remove('hidden');
  clearTimeout(window._chatNotifPopupTimer);
  window._chatNotifPopupTimer = setTimeout(() => {
    if (el) el.classList.add('hidden');
  }, 7000);
}

function renderChatNotifPopover() {
  const pop = document.getElementById('chatNotifPopover');
  if (!pop) return;
  const hasUnread = state.chatNotifications.some(n => n.unread);
  pop.innerHTML = `
    <div class="row u-a8a66962">
      <b>Chat Notifications</b>
      <div class="row">
        ${hasUnread ? `<button class="sm" data-ui-click="[&quot;markAllChatNotifsRead&quot;]">Mark all read</button>` : ''}
        <button class="sm" data-ui-click="[&quot;popHideNotifs&quot;]">✕</button>
      </div>
    </div>
    ${state.chatNotifications.map(n => `
      <div class="notif-item ${n.unread ? 'unread' : ''}" data-ui-click="[&quot;openChatNotification&quot;,&quot;${esc(n.id)}&quot;]">
        <div class="row u-row-between">
          <b class="u-fs-12-5 u-accent">${esc(resolveName(n.author_id))}</b>
          <span class="mono muted u-fs-11">${new Date(n.timestamp_ms).toLocaleTimeString()}</span>
        </div>
        <div class="muted u-fs-11">${n.issue_id?esc(spaceLabel(n.space_id))+' · Issues':n.direct_peer?'Direct message':esc(spaceLabel(n.space_id))+' · #'+esc(n.channel_id)}${n.parent_message_id ? ' (thread)' : ''}${n.is_ephemeral ? ' · Ephemeral' : ''}</div>
        <div class="u-fs-12-5 u-ellipsis">${esc(n.snippet)}</div>
      </div>`).join('') || '<div class="muted u-14334d3d">No new chat notifications.</div>'}`;
}

function popHideNotifs() {
  const pop = document.getElementById('chatNotifPopover');
  if (pop) pop.classList.add('hidden');
}

function toggleChatNotifPopover(ev) {
  if (ev) ev.stopPropagation();
  const pop = document.getElementById('chatNotifPopover');
  if (!pop) return;
  if (!pop.classList.contains('hidden')) {
    pop.classList.add('hidden');
  } else {
    renderChatNotifPopover();
    pop.classList.remove('hidden');
  }
}

document.addEventListener('click', (ev) => {
  const pop = document.getElementById('chatNotifPopover');
  const btn = document.getElementById('chatNotifBtn');
  if (pop && !pop.classList.contains('hidden') && !pop.contains(ev.target) && (!btn || !btn.contains(ev.target))) {
    pop.classList.add('hidden');
  }
});

function markAllChatNotifsRead() {
  for (const [peer,h] of directHeads) localStorage.setItem(readKey(peer),String(h.incoming));
  refreshDirectList();
  for (const n of state.chatNotifications) n.unread = false;
  updateChatNotifBadges(false);
  renderChatNotifPopover();
}

function markChannelNotifsRead(spaceId, channelId, threadId = null) {
  let changed = false;
  for (const n of state.chatNotifications) {
    if (!n.unread) continue;
    if (n.space_id === spaceId && n.channel_id === channelId) {
      if (!n.parent_message_id || n.parent_message_id === threadId) {
        n.unread = false;
        changed = true;
      }
    }
  }
  if (changed) updateChatNotifBadges(false);
}

async function openChatNotification(notifId) {
  const n = state.chatNotifications.find(x => x.id === notifId);
  if (!n) return;
  if (!(await flushPendingDocSave())) return;
  n.unread = false;
  popHideNotifs();
  const popup = document.getElementById('chatNotifPopup');
  if (popup) popup.classList.add('hidden');

  if (n.issue_id) {
    updateChatNotifBadges(false);
    location.hash = `#/${encodeURIComponent(n.space_id)}/issue/${encodeURIComponent(n.issue_id)}`;
    return;
  }
  if (n.is_reminder) {
    state.tab = 'calendar';
    document.querySelectorAll('.nav-btn').forEach(b => b.classList.toggle('active', b.dataset.tab === 'calendar'));
    await render();
    return;
  }
  chooseDirect(n.direct_peer);
  if (n.direct_peer) {
    state.activeThreadId = n.parent_message_id || null;
    state.chatQuery = '';
    updateChatNotifBadges(false);
    return openDirect(n.direct_peer);
  }
  state.space = n.space_id;
  state.tab = 'chat';
  state.channel = n.channel_id;
  state.chatQuery = '';
  state.activeThreadId = n.parent_message_id || null;
  markChannelNotifsRead(n.space_id, n.channel_id, n.parent_message_id || null);
  updateChatNotifBadges(false);
  await render();
}

async function refreshAllRefs() {
  try { state.allRefs = await api('/api/refs/all'); } catch (_) {}
}

// ============================================================================
// GLOBAL `#` ISSUE & PR AUTOCOMPLETE POPUP (works in any input / textarea)
// ============================================================================

let mentionRequest = 0;
const memberLists = new Map();
async function suggestMembers(el, query, cur) {
  hideRefAc();
  const request = ++mentionRequest, space = state.space;
  let entry = memberLists.get(space);
  if (!entry || Date.now()-entry.time>30000) {
    entry = {time:Date.now(), promise:api('/api/spaces/'+encodeURIComponent(space)+'/members')};
    memberLists.set(space,entry);
  }
  let users;
  try { users = await entry.promise; }
  catch { memberLists.delete(space); return; }
  if (request!==mentionRequest || state.space!==space || el!==document.activeElement || cur!==el.selectionStart) return;
  const q = query.toLocaleLowerCase();
  const matches = users.filter(u=>u.user_id!==state.me.user_id && u.display_name.toLocaleLowerCase().includes(q))
    .map(u=>({kind:'member',key:u.display_name,uid:u.user_id,title:u.user_id.slice(0,16)+'…',status:u.role}));
  if (!matches.length) return;
  refAcState = {inputEl:el,matches,idx:0,hashPos:cur-query.length-1,tokenLen:query.length+1};
  showRefAc(el,matches);
}

let refAcState = { inputEl: null, matches: [], idx: 0, hashPos: -1, tokenLen: 0 };

function hideRefAc() {
  mentionRequest++;
  const pop = document.getElementById('refAcPopup');
  if (pop) pop.style.display = 'none';
  refAcState.matches = [];
}

function showRefAc(anchorEl, matches) {
  let pop = document.getElementById('refAcPopup');
  if (!pop) {
    pop = document.createElement('div');
    pop.id = 'refAcPopup';
    pop.className = 'ref-ac-popup';
    document.body.appendChild(pop);
  }
  const rect = anchorEl.getBoundingClientRect();
  const top = rect.bottom + 4 + 260 > window.innerHeight ? Math.max(8, rect.top - 220) : rect.bottom + 4;
  pop.style.left = `${Math.max(4, Math.min(rect.left, window.innerWidth - 350))}px`;
  pop.style.top = `${top}px`;
  pop.style.display = 'block';
  pop.innerHTML = matches.map((r, idx) => `
    <div class="sheet-ac-item ${idx === refAcState.idx ? 'active' : ''}"
      data-ui-mousedown="[&quot;uiAcceptRef&quot;,${idx}]">
      <div class="row u-row-between">
        <span><span class="pill ${r.kind === 'pr' ? 'warn' : 'ok'}">${r.kind==='member'?'@':r.kind.toUpperCase()}</span> <b class="mono u-accent">${r.kind==='member'?'':'#'}${esc(r.key)}</b></span>
        <span class="muted u-fs-11">${esc(r.status)}</span>
      </div>
      <div class="u-46d6d52f">${esc(r.title)}${r.repo_name ? ` (${esc(r.repo_name)})` : ''}</div>
    </div>`).join('');
  pop.querySelector('.active')?.scrollIntoView({block:'nearest'});
}

function acceptRefAc(idx) {
  const item = refAcState.matches[idx];
  const el = refAcState.inputEl;
  if (!item || !el) return;
  const val = el.value;
  const insert = item.kind==='member'
    ? `@[${item.key.replace(/[\[\]\r\n]/g,' ').slice(0,120)}](user:${item.uid}) `
    : `#${item.key} `;
  const start = refAcState.hashPos;
  const end = start + refAcState.tokenLen;
  el.value = val.slice(0, start) + insert + val.slice(end);
  const newPos = start + insert.length;
  el.focus();
  el.setSelectionRange(newPos, newPos);
  el.dispatchEvent(new Event('input', { bubbles: true }));
  hideRefAc();
}

document.addEventListener('input', (ev) => {
  const el = ev.target;
  if (!el || !(el.tagName === 'TEXTAREA' || (el.tagName === 'INPUT' && (!el.type || el.type === 'text')))) return;
  if (el.id==='ceDesc' && document.getElementById('ceSpace')?.selectedOptions[0]?.dataset.base!==accountBase) return;
  if (el.classList.contains('sheet-cell-input') || el.id === 'sheetFormulaBar' || el.id === 'iq' || el.id === 'chatSearchIn') return;
  const cur = el.selectionStart ?? el.value.length;
  const before = el.value.slice(0, cur);
  if (['chatIn','threadIn','ephIn'].includes(el.id) || el.id.startsWith('editMsgBox-')) {
    const mention = before.match(/(?:^|[\s(])@([^@\n\[\]#]{0,80})$/);
    if (mention && !state.dm && state.space.startsWith('t1')) {
      suggestMembers(el, mention[1], cur);
      return;
    }
  }
  const m = before.match(/(?:^|[\s(])#([A-Za-z0-9-]{0,20})$/);
  if (!m) { hideRefAc(); return; }
  const q = m[1].toLowerCase();
  const hashPos = before.length - m[1].length - 1;
  const sorted = (state.allRefs || []).slice().sort((a, b) => (a.space_id === state.space ? -1 : 1) - (b.space_id === state.space ? -1 : 1));
  const matches = sorted.filter(r => !q || r.key.toLowerCase().includes(q) || r.title.toLowerCase().includes(q)).slice(0, 8);
  if (!matches.length) { hideRefAc(); return; }
  refAcState = { inputEl: el, matches, idx: 0, hashPos, tokenLen: m[1].length + 1 };
  showRefAc(el, matches);
}, true);

document.addEventListener('keydown', (ev) => {
  if (!refAcState.matches.length || ev.target !== refAcState.inputEl) return;
  if (ev.key === 'ArrowDown') {
    ev.preventDefault(); ev.stopPropagation();
    refAcState.idx = (refAcState.idx + 1) % refAcState.matches.length;
    showRefAc(refAcState.inputEl, refAcState.matches);
  } else if (ev.key === 'ArrowUp') {
    ev.preventDefault(); ev.stopPropagation();
    refAcState.idx = (refAcState.idx - 1 + refAcState.matches.length) % refAcState.matches.length;
    showRefAc(refAcState.inputEl, refAcState.matches);
  } else if (ev.key === 'Tab' || ev.key === 'Enter') {
    ev.preventDefault(); ev.stopPropagation();
    acceptRefAc(refAcState.idx);
  } else if (ev.key === 'Escape') {
    ev.preventDefault(); ev.stopPropagation();
    hideRefAc();
  }
}, true);
document.addEventListener('focusout', () => setTimeout(hideRefAc, 160), true);

const ISSUE_DUE = 'encollab.due_at_ms';
const ISSUE_LABELS = {
  issue_key:'Key', title:'Title', status:'Status', priority:'Priority', assignee_id:'Assignee',
  tags:'Tags', due:'Due', updated:'Updated', created:'Created', reporter_id:'Reporter', description_md:'Description'
};
const ISSUE_DATES = ['updated','created','due'];
const ISSUE_PEOPLE = ['assignee_id','reporter_id'];
const issueGroup = () => ({join:'AND', children:[]});
const issueRule = (field='status', op='=', value='') => ({field, op, values:[{mode:'literal', value}]});
const DEFAULT_ISSUE_FILTER = () => ({q:'', tree:issueGroup()});
const defaultIssueList = () => ({
  columns:Object.keys(ISSUE_LABELS).slice(0,8), sort:'updated', direction:-1
});

function issuePrefsKey(space) {
  return accountBase+`encollab_issue_prefs:${state.me.user_id}:${space}`;
}
function saveIssuePrefs() {
  if (!state.space) return;
  const {issueView, issueFilter, issueList, issueViews, board, savedIssueView} = state;
  try {
    localStorage.setItem(issuePrefsKey(state.space), JSON.stringify({issueView, issueFilter, issueList, issueViews, board, savedIssueView}));
  } catch (_) { toast('Could not save issue preferences on this device', true); }
}
function loadIssuePrefs() {
  if (!state.space) return;
  let p = {};
  try {
    p = JSON.parse(localStorage.getItem(issuePrefsKey(state.space)) ||
      localStorage.getItem(accountBase+'encollab_issue_prefs:'+state.space)) || {};
  } catch (_) {}
  state.issueSpace = state.space;
  state.selectedIssues.clear();
  state.issueView = p.issueView === 'search' ? 'search' : 'kanban';
  state.issueViews = p.issueViews || [];
  state.teamIssueViews = [];
  state.savedIssueView = p.savedIssueView || '';
  state.board = p.board || {view:'', q:''};
  state.issueList = p.issueList || defaultIssueList();
  const f = p.issueFilter || {};
  state.issueFilter = f.tree ? f : DEFAULT_ISSUE_FILTER();
  if (!f.tree) {
    state.issueFilter.q = f.q || '';
    const rules = state.issueFilter.tree.children;
    for (const key of ['status','priority','assignee_id','tag']) {
      if (f[key]) rules.push(issueRule(key==='tag'?'tags':key,'=',f[key]));
    }
    if (f.from) rules.push(issueRule(f.date_field || 'updated','>=',f.from));
    if (f.to) rules.push(issueRule(f.date_field || 'updated','<=',f.to));
  }
}

function teamIssueSpace(space = state.space) {
  return (state.teams || []).some(t => t.team_id === space);
}
function canWriteTeamIssueViews() {
  const team = (state.teams || []).find(t => t.team_id === state.space);
  return !!(team && (team.role === 'write' || team.role === 'admin'));
}
function stableStringify(value) {
  if (Array.isArray(value)) return '[' + value.map(stableStringify).join(',') + ']';
  if (value && typeof value === 'object') {
    return '{' + Object.keys(value).sort().map(k => JSON.stringify(k) + ':' + stableStringify(value[k])).join(',') + '}';
  }
  return JSON.stringify(value);
}
function sameIssueViewSettings(view, filter, list) {
  return stableStringify(view.filter) === stableStringify(filter)
    && stableStringify(view.list) === stableStringify(list);
}
function combinedIssueViews() {
  const local = (state.issueViews || []).map(v => ({
    name: v.name, filter: v.filter, list: v.list, scope: 'local', key: 'local:' + v.name
  }));
  const team = (state.teamIssueViews || []).map(v => ({
    name: v.name, filter: v.filter, list: v.list, view_id: v.view_id,
    scope: 'team', key: 'team:' + v.view_id
  }));
  return [...local, ...team];
}
function findIssueView(key) {
  if (!key) return null;
  const views = combinedIssueViews();
  return views.find(v => v.key === key) || views.find(v => v.name === key) || null;
}
function issueViewOptions(selected) {
  const views = combinedIssueViews();
  const local = views.filter(v => v.scope === 'local');
  const team = views.filter(v => v.scope === 'team');
  const option = v => `<option value="${esc(v.key)}" ${v.key === selected || (!selected && false) ? 'selected' : ''}>${esc(v.name)}</option>`;
  if (!team.length) return local.map(option).join('');
  return `${local.length ? `<optgroup label="My views">${local.map(option).join('')}</optgroup>` : ''}
    <optgroup label="Team views">${team.map(option).join('')}</optgroup>`;
}
async function loadTeamIssueViews() {
  if (!teamIssueSpace()) {
    state.teamIssueViews = [];
    currentView.teamIssueViews = [];
    return [];
  }
  const rows = await api(`/api/spaces/${encodeURIComponent(state.space)}/issue-views`).catch(() => []);
  state.teamIssueViews = Array.isArray(rows) ? rows : [];
  currentView.teamIssueViews = state.teamIssueViews;
  return state.teamIssueViews;
}

function issueDue(i) {
  const ms = Number(i.custom_fields?.find(([key]) => key === ISSUE_DUE)?.[1]);
  return ms > 0 && Number.isFinite(new Date(ms).getTime()) ? ms : null;
}
function issueDeadline(i) {
  const ms = issueDue(i);
  return ms && !/^(done|closed|resolved|cancelled|canceled)$/i.test(i.status.trim())
    ? `data-deadline="${ms}"` : '';
}
function updateDueColors() {
  document.querySelectorAll('[data-deadline]').forEach(el => {
    el.classList.toggle('issue-late', Number(el.dataset.deadline) <= Date.now());
  });
}
setInterval(updateDueColors, 5000);

function issueValue(i, key) {
  if (key.startsWith('cf:')) return i.custom_fields?.find(([k]) => k===key.slice(3))?.[1] ?? '';
  if (key === 'due') return issueDue(i);
  if (ISSUE_DATES.includes(key)) return i[key+'_at_ms'];
  return i[key] ?? '';
}
function issueDate(mode, value, now) {
  const d = mode === 'literal' ? new Date(value+'T00:00:00') : new Date(now);
  d.setHours(0,0,0,0);
  if (mode === 'days') d.setDate(d.getDate()-Number(value));
  if (mode === 'week') d.setDate(d.getDate()-(d.getDay()+6)%7);
  if (mode === 'month') d.setDate(1);
  if (mode === 'year') d.setMonth(0,1);
  return d.getTime();
}
const issueCollator = new Intl.Collator(undefined, {numeric:true, sensitivity:'base'});
function issueCompare(field, a, b) {
  if (ISSUE_DATES.includes(field)) return a-b;
  if (field==='priority') {
    const order = ['low','medium','high'];
    return order.indexOf(a.toLowerCase())-order.indexOf(b.toLowerCase());
  }
  if (field.startsWith('cf:') && a.trim() && b.trim() && Number.isFinite(+a) && Number.isFinite(+b)) return +a - +b;
  return issueCollator.compare(a,b);
}
function issueMatches(i, node, now) {
  if (node.children) {
    if (!node.children.length) return true;
    const match = child => issueMatches(i,child,now);
    return node.join === 'AND' ? node.children.every(match) : node.children.some(match);
  }
  const {field,op,values} = node;
  if (field==='any') {
    const hit = values.some(({value})=>issueQuickMatch(i,value.trim().toLowerCase()));
    return op==='does not contain' ? !hit : hit;
  }
  const raw = issueValue(i,field);
  const items = Array.isArray(raw) ? raw : [raw];
  const hit = items.some(item => values.some(({mode,value}) => {
    let a = item, b = value;
    if (ISSUE_DATES.includes(field)) {
      if (!a) return false;
      a = new Date(a).setHours(0,0,0,0);
      b = issueDate(mode,value,now);
    } else if (ISSUE_PEOPLE.includes(field)) {
      if (value==='me') b = state.me.user_id;
      if (value==='unassigned') b = '';
    }
    if (ISSUE_PEOPLE.includes(field)) return a===b;
    if (op==='contains') return a.toLowerCase().includes(b.toLowerCase());
    const cmp = issueCompare(field,a,b);
    switch (op) {
      case '<': return cmp<0;
      case '>': return cmp>0;
      case '<=': return cmp<=0;
      case '>=': return cmp>=0;
      default: return cmp===0;
    }
  }));
  return op==='<>' ? !hit : hit;
}
function issueDisplay(i,key) {
  const value = issueValue(i,key);
  if (ISSUE_PEOPLE.includes(key)) return state.spaceMembers.find(m=>m.user_id===value)?.display_name || resolveName(value);
  if (!value) return '';
  if (ISSUE_DATES.includes(key)) return key==='due' ? new Date(value).toLocaleString() : new Date(value).toLocaleDateString();
  return Array.isArray(value) ? value.join(', ') : value;
}
// Match literal fragments independently of visible columns and SQLite token boundaries.
function issueQuickMatch(issue, needle) {
  const includes = value => String(value ?? '').toLowerCase().includes(needle);
  return [issue.issue_key, issue.title, issue.description_md, issue.status, issue.priority,
    issue.assignee_id, issue.reporter_id].some(includes)
    || issue.tags?.some(tag => includes('#'+tag))
    || issue.custom_fields?.some(([,value]) => includes(value))
    || ISSUE_PEOPLE.some(key => includes(issueDisplay(issue,key)))
    || ISSUE_DATES.some(key => includes(issueDisplay(issue,key)));
}

function issueRows(rows) {
  const {sort,direction} = state.issueList;
  const now = Date.now();
  const val = i => ISSUE_PEOPLE.includes(sort) || sort==='tags' ? issueDisplay(i,sort) : issueValue(i,sort);
  return rows.filter(i=>issueMatches(i,state.issueFilter.tree,now)).sort((a,b)=>{
    const x = val(a), y = val(b);
    if (!x || !y) return Number(!x)-Number(!y);
    return direction * issueCompare(sort,x,y);
  });
}

function bindChrome() {
  document.getElementById('navClose')?.addEventListener('click', closeNav);
  document.getElementById('syncBtn')?.addEventListener('click', syncNow);
  const collapse = document.getElementById('collapseNav');
  function setCollapsed(hidden) {
    document.body.classList.toggle('nav-collapsed', hidden);
    collapse.textContent = hidden ? '>' : '<';
    collapse.setAttribute('aria-expanded', String(!hidden));
  }
  setCollapsed(localStorage.getItem('navCollapsed') === '1');
  collapse.onclick = () => {
    setCollapsed(!document.body.classList.contains('nav-collapsed'));
    localStorage.setItem('navCollapsed', document.body.classList.contains('nav-collapsed') ? '1' : '0');
  };
  document.getElementById('navToggle')?.addEventListener('click', toggleNav);
  document.getElementById('chatNotifBtn')?.addEventListener('click', toggleChatNotifPopover);
  document.getElementById('lockBtn')?.addEventListener('click', lockKeystore);
  document.querySelectorAll('.nav-btn[data-tab]').forEach((btn) => {
    btn.addEventListener('click', () => switchTab(btn.dataset.tab));
  });
  document.getElementById('modalBackdrop')?.addEventListener('click', (ev) => {
    if (ev.target.id === 'modalBackdrop') closeModal();
  });
}

async function init() {
  bindChrome();
  state.me = await api('/api/me');
  const title = state.me.server_role === 'ordinary' ? "You are an ordinary user on this server; you cannot create teams" : "You have elevated rights on this server and can create teams";
  document.getElementById('meBox').innerHTML =
    `<b>${esc(state.me.display_name)}</b> <span class="pill ok">${esc(state.me.server_role)}</span><br/>` +
    `<button class="sm u-mt-6" title="Copy UserID" data-ui-click="[&quot;uiCopy&quot;,&quot;${esc(state.me.user_id)}&quot;,&quot;Copied UserID&quot;]">Copy ID</button>`;
  if (state.me.server_role === 'owner') document.getElementById('adminNav').classList.remove('hidden');
  await refreshSpaces();
  // Subscribing can immediately replay queued events and trigger a render.
  connectLocalWs();
  await startAccounts().catch(console.warn);
  updateChatNotifBadges(false);
  updateContactsNavBadge();
  loadIssuePrefs();
  refreshAllRefs();
  if (osNotificationsEnabled()) ensureOsNotificationPermission();
  if (window.location.hash.startsWith('#/')) await applyHashRoute(window.location.hash);
  else await render();
}

async function refreshSpaces() {
  state.teams = await api('/api/teams');
  state.contacts = await api('/api/contacts');
  updateContactsNavBadge();
  if (!state.space) state.space = state.teams[0]?.team_id || state.me.user_id;
  drawAccounts();
  const alerts = await api('/api/alerts');
  const ab = document.getElementById('alertBadge');
  if (alerts.length) {
    ab.style.color = 'var(--danger)';
    ab.textContent = alerts.length === 1 ? '1 security alert' : `${alerts.length} security alerts`;
    ab.style.cursor = 'pointer';
    ab.onclick = () => openModal(
      `<h3>Security Alerts</h3>` +
      alerts.map(a => `<div class="alert-banner mono">${esc(a.space_id)}: ${esc(a.message)}</div>`).join('') +
      `<button data-ui-click="[&quot;closeModal&quot;]">Close</button> <button class="alert-banner" data-ui-click="[&quot;clearAlerts&quot;]">Clear alerts</button>`
    );
  }
}
async function clearAlerts() {
  try {
    await api('/api/clearalerts', { method: 'POST' });
    closeModal();
    const alertBadge = document.getElementById('alertBadge');
    if (alertBadge) {
      alertBadge.textContent = 'No alerts';
      alertBadge.style.color = '';
    }
  } catch (e) {
    toast('Failed to clear alerts: ' + e.message, true);
  }
}
async function syncNow() {
  try {
    const r = await api(`/api/sync/${encodeURIComponent(state.space)}`, { method: 'POST' });
    await refreshSpaces();
    await render();
    toast(`Synced: ${r.applied} new, ${r.rejected} rejected`);
  } catch (e) { toast('Sync error: ' + e.message, true); }
}

async function lockKeystore() {
  if (!(await flushPendingDocSave())) return;
  await fetch(accountBase+'/setup/lock', { method: 'POST', credentials: 'same-origin' });
  window.location.reload();
}

function toggleNav() {
  document.querySelector('aside')?.classList.toggle('open');
}
function closeNav() {
  document.querySelector('aside')?.classList.remove('open');
}

async function switchTab(t) {
  if (!(await flushPendingDocSave())) return;
  state.tab = t;
  closeNav();
  render();
}

// Render only the affected view from its last local snapshot plus committed
// rows. Serialize deliveries, including those received during initial loading.
function enqueueChange(change) {
  updatingView = updatingView.then(() => {
    if (loadingView) loadingView.push(change);
    else return applySpaceChange(...change);
  }).catch(e => console.warn('Could not apply space update', e));
  return updatingView;
}

function replaceRow(rows, field, id, row) {
  const at = rows.findIndex(x => x[field] === id);
  if (at >= 0) rows.splice(at, 1, ...(row ? [row] : []));
  else if (row) rows.push(row);
}

function showNewVersion(el, label) {
  let btn = el.querySelector('#newVersion');
  if (!btn) {
    btn = document.createElement('button');
    btn.id = 'newVersion';
    btn.className = 'sm primary';
    btn.onclick = async () => { if (await flushPendingDocSave()) render(); };
    el.prepend(btn);
  }
  btn.textContent = label;
}

async function applySpaceChange(space, d, base = accountBase) {
  const el = document.getElementById('content');
  const v = currentView;
  const r = d.row;
  if (d.type === 'workspace' && r) {
    const team = state.teams.find(t => t.team_id === space);
    if (team) team.name = r.name;
    if (space === state.space && !['calendar','activity','search','manage'].includes(state.tab)) {
      v.workspace = r;
      document.getElementById('headerTitle').textContent = state.tab.toUpperCase()+' — '+spaceLabel(space);
      if (state.tab === 'issues' && v.issues) {
        if (v.editingFilters) return showNewVersion(el,'Team changed · Refresh search');
        await renderIssues(el,v.issues);
      }
    }
    return;
  }
  if (d.type === 'pr' || d.type === 'issue') {
    const key = r?.issue_key || r?.pr_key || d.key;
    state.allRefs = state.allRefs.filter(x => x.space_id !== space || x.kind !== d.type || x.key !== key);
    if (r) state.allRefs.push({space_id:space,kind:d.type,key,id:r.issue_id || r.pr_id,
      title:r.title,status:r.status || r.state,repo_name:r.repo_name});
  }
  if (d.type === 'calendar' && state.tab === 'calendar' && v.calendar) {
    const rows = v.calendar.filter(e => e.base !== base || e.space_id !== space || e.event_id !== d.id);
    if (r) rows.push({...r, base});
    return renderCalendar(el,rows.sort((a,b) => a.start_ms-b.start_ms));
  }
  if (space !== state.space) return;
  if (d.type === 'channel_notifications') {
    updateChannelMode(space,d.channel_id,d.mode);
    return;
  }
  if (state.tab === 'chat' && v.messages && !state.dm) {
    if (d.type === 'channels') visibleDirectChannels = d.rows;
    else if (d.type === 'ephemeral' && d.channel_id === state.channel) {
      v.eph.push(r);
      if (v.eph.length > 200) v.eph.shift();
    } else if (d.type === 'message' && d.channel_id === state.channel) {
      if (state.chatQuery) return showNewVersion(el,'Messages changed · Refresh search');
      replaceRow(v.messages,'message_id',d.message_id,r);
      v.messages.sort((a,b) => a.timestamp_ms-b.timestamp_ms);
    } else return;
    if (!state.editingMsgId && !state.call.active) await refreshChatView(state.dm);
    return;
  }
  if (d.type === 'files' && state.tab === 'files' && v.files) {
    replaceRow(v.files,'path',d.path,null);
    for (const row of d.rows) replaceRow(v.files,'path',row.path,row);
    v.files.sort((a,b) => a.path.localeCompare(b.path));
    if (!state.activeFile) return renderFiles(el,v.files);
    if (state.activeFile.path !== d.path) return;
    const file = v.files.find(f => f.path === d.path);
    if (file && d.editor_origin === editorOrigin) {
      // Save acknowledgements can race the HTTP response and subsequent edits.
      // Refresh metadata without replacing the editor or clearing dirty state.
      state.activeFile = file;
      const pending = state.docSavePending;
      if (pending?.kind === 'text' && pending.space === space && pending.path === d.path)
        pending.versionId = file.version_id;
      const size = document.getElementById('activeFileSize');
      if (size) size.textContent = file.total_size + ' B';
      return;
    }
    // Live-doc pushes already carry the locally merged text. Apply that in
    // place unless unsaved edits would be overwritten or the file is gone.
    // Toolbar focus inside #content is not an unsaved edit.
    const liveDoc = ['rdoc','md','deck','sheet'].includes(docKind(d.path));
    if (!file || typeof d.content !== 'string' || state.docDirty ||
        (!liveDoc && el.contains(document.activeElement))) {
      if (!file || file.version_id !== state.activeFile.version_id || typeof d.content === 'string')
        showNewVersion(el,file ? 'File changed · Reload' : 'File deleted · Back to files');
      if (!file) document.getElementById('newVersion').onclick = backToFiles;
      return;
    }
    if (liveDoc) {
      await renderFiles(el,v.files,{content:d.content});
    }
    return;
  }
  if (state.tab === 'issues') {
    if (d.type === 'issue_views') {
      v.teamIssueViews = d.rows || [];
      state.teamIssueViews = v.teamIssueViews;
      if (v.editingFilters) return showNewVersion(el,'Team views changed · Refresh search');
      if (v.issues) return renderIssues(el,v.issues);
      return;
    }
    if (v.issues && d.type === 'issue') {
      if (v.editingFilters || document.activeElement?.id === 'iq')
        return showNewVersion(el,'Issues changed · Refresh search');
      replaceRow(v.issues,'issue_id',d.id,r);
      return renderIssues(el,v.issues);
    }
    const detail = v.issue;
    if (!detail) return;
    const id = detail.issue.issue_id;
    if (d.type === 'issue' && d.id === id) {
      if (!r) return showNewVersion(el,'Issue deleted · Reload');
      Object.assign(detail,{issue:r,comments:d.comments,activity:d.activity});
    } else if (d.type === 'links') {
      const change = d.changes.find(([key]) => key === id);
      if (!change) return;
      detail.links = change[1];
    }
    else if (d.type === 'unlink') detail.links = detail.links.filter(l => l.link_id !== d.id);
    else if (d.type === 'git_links') {
      const link = d.links.find(([k]) => k.toUpperCase() === detail.issue.issue_key.toUpperCase());
      if (!link) return;
      detail.git_links = link[1];
    } else return;
    if (state.issueEditingTitle || state.issueEditingDesc || el.querySelector('#idComment')?.value ||
        el.contains(document.activeElement)) return showNewVersion(el,'Issue changed · Reload');
    return renderIssuePage(el,id,window._activeKanbanCols,detail);
  }
  if (state.tab !== 'git') return;
  if (d.type === 'repo' && r && v.repos && !state.activeRepo) {
    replaceRow(v.repos,'repo_name',r.repo_name,r);
    return renderGit(el,v);
  }
  if (!state.activeRepo || !v.prs) return;
  if (d.type === 'pr' && r?.repo_name === state.activeRepo) {
    replaceRow(v.prs,'pr_id',r.pr_id,r);
    const tab = document.getElementById('prTab');
    if (tab) tab.textContent = 'Pull Requests ('+v.prs.filter(x => x.state === 'open').length+')';
    if (state.activeRepoView !== 'prs') return;
    if (state.activePrId) {
      if (v.pr?.pr.pr_id !== r.pr_id) return;
      Object.assign(v.pr,{pr:r,reviews:d.reviews});
      if (el.querySelector('#prRevBody')?.value) return showNewVersion(el,'Review changed · Reload');
    }
    return renderGit(el,v);
  }
  if (d.type === 'git_ref' && d.repo === state.activeRepo && d.ref_name.startsWith('refs/heads/')) {
    const name = d.ref_name.slice(11);
    const branches = window._activeRepoBranches;
    const old = branches.find(b => b.name === name);
    if (old?.oid === d.oid) return;
    replaceRow(branches,'name',name,{name,ref_name:d.ref_name,oid:d.oid,is_head:!!old?.is_head,last_subject:'',last_date:''});
    if (state.activeRepoView === 'branches') return renderGit(el,v);
    // Keep the rendered tree/downloads pinned to the displayed commit. Loading
    // the new tree may require downloading packs and is a user action.
    showNewVersion(el,name+' updated to '+d.oid.slice(0,10)+' · Load changes');
  }
}

let viewVersion = 0;
async function render() {
  const pending = loadingView = loadingView || [];
  const version = ++viewVersion;
  currentView = {};
  syncHashFromState();
  document.querySelectorAll('.nav-btn').forEach(b => b.classList.toggle('active', b.dataset.tab === state.tab));
  const el = document.getElementById('content');
  markWorkspace();
  const shared = {activity:'Activity',search:'Search',manage:'Manage accounts',calendar:'Calendar'}[state.tab];
  document.getElementById('headerTitle').textContent = shared ? shared+' · All accounts' :
    `${state.tab.toUpperCase()} — ${spaceLabel(state.space)}`;
  try {
    if (state.tab === 'chat') { await renderChat(el); hydrateProfiles(el); }
    else if (state.tab === 'issues') await renderIssues(el);
    else if (state.tab === 'calendar') await renderCalendar(el);
    else if (shared) {
      el.innerHTML = '<section class="card" id="accountPanel"></section>';
      await showAccountView(state.tab==='manage' ? 'Manage' : shared);
    }
    else if (state.tab === 'files') await renderFiles(el);
    else if (state.tab === 'git') await renderGit(el);
    else if (state.tab === 'contacts') await renderContacts(el);
    else if (state.tab === 'storage') await renderStorage(el);
    else if (state.tab === 'security') await renderSecurity(el);
    else if (state.tab === 'admin') await renderAdmin(el);
  } catch (e) {
    if (version === viewVersion) el.innerHTML = `<div class="alert-banner">${esc(e.message)}</div>`;
  } finally {
    if (viewVersion === version) {
      loadingView = null;
      for (const change of pending) enqueueChange(change);
    }
  }
}

// ============================================================================
// 1. CHAT, THREADS, EPHEMERAL ROOMS & WEBRTC CALLS
// ============================================================================

const QUICK_EMOJIS = ['👍', '❤️', '🚀', '👀', '🎉'];
const PICKER_EMOJIS = [
  '👍', '👎', '❤️', '🔥', '🚀', '🎉', '👀', '😂',
  '😄', '😊', '🤔', '😮', '😢', '🙌', '👏', '🙏',
  '💯', '✅', '❌', '⚠️', '🐛', '🔧', '📌', '💡',
  '🎯', '🦀', '🔒', '🔑', '📅', '📄', '☕', '✨',
];

function getRootThreadId(m, byId) {
  let cur = m;
  const seen = new Set([cur.message_id]);
  while (cur.reply_to && byId.has(cur.reply_to) && !seen.has(cur.reply_to)) {
    seen.add(cur.reply_to);
    cur = byId.get(cur.reply_to);
  }
  return cur.message_id;
}

function reactionButtons(m) {
  const reactionsHtml = (m.reactions || []).map(([emoji, users]) => {
    const mine = users.includes(state.me.user_id);
    const who = users.map(u => resolveName(u)).join(', ');
    return `<button type="button" class="react-pill ${mine ? 'mine' : ''}" title="${esc(who)}" data-chat-action="react" data-msg="${esc(m.message_id)}" data-emoji="${esc(emoji)}" data-added="${!mine}">${esc(emoji)} ${users.length}</button>`;
  }).join('');
  return `${reactionsHtml}
        ${reactionsHtml ? `<button type="button" class="react-pill" title="Add any emoji" data-chat-action="emoji-picker" data-msg="${esc(m.message_id)}">+</button>` : ''}`;
}

function renderChatMsgCard(m, opts) {
  const { grouped, q, threadRepliesMap, isInThreadPanel } = opts;
  const authorName = resolveName(m.author_id);
  const initial = (authorName[0] || '?').toUpperCase();
  const isMine = m.author_id === state.me.user_id;
  const byId = window._chatMsgsMap;
  const rootId = getRootThreadId(m, byId);
  const parent = m.reply_to ? byId.get(m.reply_to) : null;
  const threadReplies = !isInThreadPanel ? (threadRepliesMap.get(m.message_id) || []) : [];


  return `
  <div class="msg-item ${grouped ? 'msg-grouped' : ''} ${m.pinned ? 'msg-pinned' : ''}" id="${isInThreadPanel ? 'tmsg-' : 'msg-'}${esc(m.message_id)}">
    <div class="row u-row-between">
      ${grouped ? `<span class="mono muted u-fs-11">${new Date(m.timestamp_ms).toLocaleTimeString()}</span>` : `
        <div class="row u-62da0679">
          <span class="msg-avatar" data-profile="${esc(m.author_id)}" data-ui-bg="${spaceColor(m.author_id)}">${esc(initial)}</span>
          <b class="u-accent u-fs-12-5">${esc(authorName)}</b>
          <span class="mono muted u-fs-11 no-thread-hover">${new Date(m.timestamp_ms).toLocaleTimeString()}</span>
          ${q ? `<span class="tag u-pointer" data-chat-action="jump-chan" data-chan="${esc(m.channel_id)}" data-thread="${m.reply_to ? esc(rootId) : ''}">#${esc(m.channel_id)}</span>` : ''}
          ${m.edited ? '<span class="muted u-fs-11">(edited)</span>' : ''}
          ${m.pinned ? '<span class="pill warn">📌 Pinned</span>' : ''}
        </div>`}
      ${m.pending ? '<span class="pill warn">Pending sync</span>' : ''}
      <div class="msg-actions">
        ${QUICK_EMOJIS.map(em => `<button type="button" class="sm u-0e0653f0 no-thread" data-chat-action="react" data-msg="${esc(m.message_id)}" data-emoji="${esc(em)}" data-added="true">${em}</button>`).join('')}
        <button type="button" class="sm u-pad-sm" title="Any emoji reaction" data-chat-action="emoji-picker" data-msg="${esc(m.message_id)}">😊<span class="no-thread">+</span></button>
        ${!isInThreadPanel ? `<button type="button" class="sm u-pad-sm" data-chat-action="open-thread" data-msg="${esc(rootId)}">💬 Reply</button>` : ''}
        <button type="button" class="sm u-pad-sm no-thread" data-chat-action="pin" data-msg="${esc(m.message_id)}" data-pinned="${!m.pinned}">${m.pinned ? 'Unpin' : 'Pin'}</button>
        ${isMine ? `<button type="button" class="sm u-pad-sm" data-chat-action="edit" data-msg="${esc(m.message_id)}">Edit</button>` : ''}
        ${isMine ? `<button type="button" class="sm danger u-pad-sm" data-chat-action="del" data-msg="${esc(m.message_id)}" data-chan="${esc(m.channel_id)}">Del</button>` : ''}
      </div>
    </div>
    ${!isInThreadPanel && m.reply_to ? `
      <div class="reply-quote u-pointer" data-chat-action="open-thread" data-msg="${esc(rootId)}">
        💬 Replied in thread${parent ? ` to <b>${esc(resolveName(parent.author_id))}</b>: ${esc(parent.body_md.slice(0, 75))}` : ''}
      </div>` : ''}
    ${state.editingMsgId === m.message_id ? `
      <div class="u-mt-6">
        <textarea id="editMsgBox-${esc(m.message_id)}" rows="2">${esc(m.body_md)}</textarea>
        <div class="row u-mt-4">
          <button type="button" class="sm primary" data-chat-action="save-edit" data-msg="${esc(m.message_id)}" data-chan="${esc(m.channel_id)}">Save</button>
          <button type="button" class="sm" data-chat-action="cancel-edit">Cancel</button>
        </div>
      </div>` : `
      <div class="u-mt-4">${renderMarkdown(m.body_md, '')}</div>`}
    ${m.attachment ? `<a download="${esc(m.attachment.name)}" href="${esc(m.attachment.url)}">↓ ${esc(m.attachment.name)}</a>` : ''}
    ${m.calendar_invite ? `
      <div class="invite-card">
        <b>Calendar Invite: ${esc(m.calendar_invite.title)}</b><br/>
        <span class="mono">${new Date(m.calendar_invite.start_ms).toLocaleString()} → ${new Date(m.calendar_invite.end_ms).toLocaleString()}</span><br/>
        <span class="muted">${esc(m.calendar_invite.location)}</span>
        <div class="row u-mt-6">
          <button type="button" class="sm primary" data-chat-action="rsvp" data-msg="${esc(m.message_id)}" data-status="accepted">Accept</button>
          <button type="button" class="sm" data-chat-action="rsvp" data-msg="${esc(m.message_id)}" data-status="tentative">Tentative</button>
          <button type="button" class="sm danger" data-chat-action="rsvp" data-msg="${esc(m.message_id)}" data-status="declined">Decline</button>
        </div>
      </div>` : ''}
    <div class="react-row">${reactionButtons(m)}</div>
    ${(!isInThreadPanel && threadReplies.length) ? `
      <div>
        <button type="button" class="sm thread-pill" data-chat-action="open-thread" data-msg="${esc(m.message_id)}">
          💬 ${threadReplies.length} ${threadReplies.length === 1 ? 'reply' : 'replies'} · View thread
        </button>
      </div>` : ''}
  </div>`;
}

const channelModes = [
  ['all', 'All messages and threads'],
  ['messages', 'Messages and replies to me'],
  ['mentions', 'Only @mentions'],
  ['never', 'Never notify'],
];
const savingChannelModes = new Set();
function updateChannelMode(space, channel, mode) {
  if (state.space !== space) return;
  const row = visibleDirectChannels.find(c => c.channel_id === channel);
  if (row) row.notification_mode = mode;
  const select = document.getElementById('channelNotifications');
  if (select && !state.dm && state.channel === channel) {
    select.value = mode;
    select.disabled = savingChannelModes.has(space + ':' + channel);
  }
}

async function saveChannelMode(space, channel, select) {
  const key = space + ':' + channel;
  savingChannelModes.add(key);
  select.disabled = true;
  try {
    const mode = await api('/api/spaces/' + encodeURIComponent(space) + '/channel_notifications', {
      method:'POST', body:JSON.stringify({channel_id:channel, mode:select.value})
    });
    updateChannelMode(space,channel,mode);
  } catch (e) {
    toast('Could not save channel notifications. ' + e.message, true);
  } finally {
    savingChannelModes.delete(key);
    const row = visibleDirectChannels.find(c => c.channel_id === channel);
    updateChannelMode(space,channel,row?.notification_mode || 'all');
  }
}

let visibleDirectChannels = [];
async function renderChat(el, fromMemory = false) {
  const version = ++chatVersion;
  const peer = state.dm;
  const channels = fromMemory ? visibleDirectChannels : await api(`/api/spaces/${encodeURIComponent(state.space)}/channels`).catch(e => { if (peer) return []; throw e; });
  if (version !== chatVersion || state.tab !== 'chat') return;
  if (!channels.some(c => c.channel_id === state.channel)) channels.unshift({ channel_id: 'general', name: 'general', topic: '' });
  const curChan = peer ? {name:resolveName(peer),topic:'Direct message · Encrypted attachments up to 8 MiB'} : channels.find(c => c.channel_id === state.channel) || { channel_id: state.channel, name: state.channel, topic: '' };
  window._curChan = curChan;
  if (!peer) markChannelNotifsRead(state.space, state.channel, state.activeThreadId);
  const q = state.chatQuery.trim();
  visibleDirectChannels = channels;
  const msgs = peer ? directView(peer).filter(m => !q || (m.body_md+' '+(m.attachment?.name||'')).toLowerCase().includes(q.toLowerCase())) : fromMemory ? currentView.messages : q
    ? await api(`/api/spaces/${encodeURIComponent(state.space)}/messages/search?q=${encodeURIComponent(q)}`)
    : await api(`/api/spaces/${encodeURIComponent(state.space)}/messages?channel=${encodeURIComponent(state.channel)}`);
  const isTeam = !peer && state.space.startsWith('t1');
  const eph = fromMemory ? currentView.eph : isTeam ? await api(`/api/spaces/${encodeURIComponent(state.space)}/ephemeral?room=${encodeURIComponent(state.channel)}`) : [];

  if (version !== chatVersion || state.tab !== 'chat' || peer !== state.dm) return;
  currentView.messages = msgs;
  currentView.eph = eph;
  if (peer) readDirectThrough(peer,directHistory.get(peer).after);
  window._chatMsgsMap = new Map(msgs.map(m => [m.message_id, m]));
  const threadRepliesMap = new Map();
  for (const m of msgs) {
    if (m.reply_to && window._chatMsgsMap.has(m.reply_to)) {
      const rootId = getRootThreadId(m, window._chatMsgsMap);
      if (rootId && rootId !== m.message_id) {
        if (!threadRepliesMap.has(rootId)) threadRepliesMap.set(rootId, []);
        threadRepliesMap.get(rootId).push(m);
      }
    }
  }

  // Replies stay off the main channel unless `also_in_channel` was checked (or during search)
  const mainMsgs = q
    ? msgs
    : msgs.filter(m => !m.reply_to || m.also_in_channel || !window._chatMsgsMap.has(m.reply_to));

  const pinnedCount = msgs.filter(m => m.pinned).length;
  const threadParent = state.activeThreadId ? window._chatMsgsMap.get(state.activeThreadId) : null;
  if (state.activeThreadId && !threadParent) state.activeThreadId = null;
  const activeThreadReplies = threadParent ? (threadRepliesMap.get(threadParent.message_id) || []) : [];

  el.innerHTML = `
    <div class="chat-layout ${threadParent ? 'has-thread' : ''}">
      <div class="card">
        <div class="row u-row-between u-mb-8">
          <b>Channels</b>
          <button class="sm" data-ui-click="[&quot;openCreateChannelModal&quot;]">+</button>
        </div>
        ${channels.map(c => `
          <button class="nav-btn ${!peer && c.channel_id === state.channel ? 'active' : ''} u-mb-4"
            title="${esc(c.topic || '')}"
            data-ui-click="[&quot;uiSelectChannel&quot;,&quot;${esc(c.channel_id)}&quot;]"># ${esc(c.name)}</button>
        `).join('')}
        <h4 class="dm-title">Direct messages</h4>
        <div id="directList">${directList()}</div>
      </div>
      <div>
        <div class="card">
          <div class="row-wrap u-row-between u-mb-10">
            <div>
              <div class="row">
                <h4 class="u-m-0">${peer?'':'#'}${esc(curChan.name)}</h4>
                ${peer?'<span id="dmStatus" class="muted"></span>':''}
                <span class="pill ok">Encrypted</span>
                ${pinnedCount ? `<button class="sm" data-ui-click="[&quot;openPinnedMessagesModal&quot;]">📌 Pinned (${pinnedCount})</button>` : ''}
                ${peer?'':`<button class="sm" data-ui-click="[&quot;openEditTopicModal&quot;]" title="Edit channel topic">✎ Topic</button>`}
              </div>
              ${peer ? '' : `<label class="row-wrap u-mt-6">
                <span class="muted">Notifications</span>
                <select id="channelNotifications" aria-label="Channel notifications">
                  ${channelModes.map(([value,label]) =>
                    `<option value="${value}" ${value === (curChan.notification_mode || 'all') ? 'selected' : ''}>${label}</option>`
                  ).join('')}
                </select>
              </label>`}
              ${curChan.topic ? `<div class="muted u-33ad0287">${esc(curChan.topic)}</div>` : ''}
            </div>
            <div class="row u-22bf5aea">
              <input id="chatSearchIn" placeholder="Search chat..." value="${esc(state.chatQuery)}" />
              <button class="sm" data-ui-click="[&quot;uiSearchChat&quot;]">Search</button>
              ${q ? `<button class="sm" data-ui-click="[&quot;uiClearChatSearch&quot;]">Clear</button>` : ''}
            </div>
          </div>

          <div class="msg-list" id="chatMsgList">
            ${mainMsgs.map((m, idx) => {
              const prev = idx > 0 ? mainMsgs[idx - 1] : null;
              const grouped = !q && prev && prev.author_id === m.author_id && (m.timestamp_ms - prev.timestamp_ms) < 300_000 && !m.reply_to && !prev.pinned && !(threadRepliesMap.get(prev.message_id)?.length);
              return renderChatMsgCard(m, { grouped, q, threadRepliesMap, isInThreadPanel: false });
            }).join('') || '<div class="muted">No messages yet. Drop files, paste screenshots (Ctrl+V), or type # to link Issues/PRs.</div>'}
          </div>

          <div class="chat-composer" id="chatComposer"
            data-ui-dragover="[&quot;uiDragOver&quot;,&quot;$el&quot;]"
            data-ui-dragleave="[&quot;uiDragLeave&quot;,&quot;$el&quot;]"
            data-ui-drop="[&quot;handleChatFileDrop&quot;,&quot;$event&quot;,&quot;$el&quot;,false]">
            ${state.chatAttachments.length ? `
              <div class="attach-chips">
                ${state.chatAttachments.map((a, idx) => `
                  <span class="attach-chip">
                    <span>${a.is_image ? '🖼️' : '📄'} ${esc(a.name)}</span>
                    <button class="sm u-pad-xs" data-ui-click="[&quot;uiRemoveChatAttachment&quot;,${idx}]">×</button>
                  </span>`).join('')}
              </div>` : ''}
            <textarea id="chatIn" rows="2" placeholder="Message ${peer?'':'#'}${esc(curChan.name)} · Enter to send, Shift+Enter newline${isTeam?', @ mention':''}">${esc(state.chatDraft)}</textarea>
            <div class="row-wrap u-9f6abd12">
              <div class="row">
                <label class="u-pointer">
                  <input type="file" multiple data-ui-change="[&quot;uploadChatFiles&quot;,&quot;$files&quot;,false]" class="hidden" />
                  <span class="btn-like-sm">📎 Attach File / Image</span>
                </label>
                ${peer?'':`<button class="sm" data-ui-click="[&quot;openChatInviteModal&quot;]" title="Share Calendar Invite">📅 Invite</button>`}
              </div>
              <button class="sm primary" data-ui-click="[&quot;sendChat&quot;]">Send Message</button>
            </div>
          </div>
        </div>

        ${isTeam ? `
        <div class="card">
          <div class="row-wrap u-row-between u-mb-8">
            <h4 class="u-m-0">Ephemeral Chat &amp; Call: #${esc(state.channel)} <span class="pill warn">Ephemeral</span></h4>
            <div class="row">
              ${state.call.active ? `
                <span class="pill ok mono">SFrame: ${esc(state.call.sframeFp)}</span>
                <button class="sm" data-ui-click="[&quot;toggleMic&quot;]">${state.call.micMuted ? 'Unmute' : 'Mute'}</button>
                <button class="sm" data-ui-click="[&quot;toggleCam&quot;]">${state.call.camOff ? 'Cam On' : 'Cam Off'}</button>
                <button class="sm" data-ui-click="[&quot;shareScreen&quot;]">Screen</button>
                <button class="sm danger" data-ui-click="[&quot;hangupCall&quot;]">Leave Call</button>
              ` : `
                <button class="sm primary" data-ui-click="[&quot;startEphemeralCall&quot;,false]">Audio Call</button>
                <button class="sm primary" data-ui-click="[&quot;startEphemeralCall&quot;,true]">Video Call</button>
              `}
              <button class="sm danger" data-ui-click="[&quot;wipeEph&quot;]">Wipe Buffer</button>
            </div>
          </div>
          ${state.call.active ? `<div id="callGrid" class="call-grid"></div>` : ''}
          <div class="msg-list u-f20dcd8a">
            ${eph.map(m => `<div class="msg-item"><b class="u-d634c3dc">${esc(resolveName(m.sender_user_id))}</b>: ${renderMarkdown(m.body, '')}</div>`).join('') || '<div class="muted">No messages yet. Ephemeral messages are never stored on disk.</div>'}
          </div>
          <div class="row">
            <input id="ephIn" placeholder="Send ephemeral message (supports Markdown & #links)..." />
            <button data-ui-click="[&quot;sendEph&quot;]">Send Ephemeral</button>
          </div>
        </div>` : ''}
      </div>

      ${threadParent ? `
        <div class="card thread-panel">
          <div class="row u-b0f7af96">
            <div>
              <b>Thread</b>
              <span class="muted u-d005d945">#${esc(curChan.name)}</span>
            </div>
            <button class="sm" data-ui-click="[&quot;closeThreadPanel&quot;]">✕</button>
          </div>
          <div class="thread-list" id="threadMsgList">
            ${renderChatMsgCard(threadParent, { grouped: false, q: '', threadRepliesMap, isInThreadPanel: true })}
            <div class="muted u-f5d531cb">${activeThreadReplies.length} ${activeThreadReplies.length === 1 ? 'reply' : 'replies'}</div>
            ${activeThreadReplies.map(r => renderChatMsgCard(r, { grouped: false, q: '', threadRepliesMap, isInThreadPanel: true })).join('')}
          </div>
          <div class="chat-composer" id="threadComposer"
            data-ui-dragover="[&quot;uiDragOver&quot;,&quot;$el&quot;]"
            data-ui-dragleave="[&quot;uiDragLeave&quot;,&quot;$el&quot;]"
            data-ui-drop="[&quot;handleChatFileDrop&quot;,&quot;$event&quot;,&quot;$el&quot;,true]">
            ${state.threadAttachments.length ? `
              <div class="attach-chips">
                ${state.threadAttachments.map((a, idx) => `
                  <span class="attach-chip">
                    <span>${a.is_image ? '🖼️' : '📄'} ${esc(a.name)}</span>
                    <button class="sm u-pad-xs" data-ui-click="[&quot;uiRemoveThreadAttachment&quot;,${idx}]">×</button>
                  </span>`).join('')}
              </div>` : ''}
            <textarea id="threadIn" rows="2" placeholder="Reply in thread...">${esc(state.threadDraft)}</textarea>
            <label class="row muted u-80b3d5a0">
              <input type="checkbox" id="threadAlsoChk" ${state.threadAlsoChannel ? 'checked' : ''} data-ui-change="[&quot;uiThreadAlso&quot;,&quot;$checked&quot;]" class="u-w-auto" />
              <span>Also send to #${esc(curChan.name)}</span>
            </label>
            <div class="row-wrap u-299d3b0b">
              <label class="u-pointer">
                <input type="file" multiple data-ui-change="[&quot;uploadChatFiles&quot;,&quot;$files&quot;,true]" class="hidden" />
                <span class="btn-like-sm">📎 Attach</span>
              </label>
              <button class="sm primary" data-ui-click="[&quot;sendThreadReply&quot;]">Reply</button>
            </div>
          </div>
        </div>` : ''}
    </div>`;

  const modeSelect = document.getElementById('channelNotifications');
  if (modeSelect) {
    const space = state.space, channel = state.channel;
    modeSelect.disabled = savingChannelModes.has(space + ':' + channel);
    modeSelect.addEventListener('change', () => saveChannelMode(space, channel, modeSelect));
  }
  const chatIn = document.getElementById('chatIn');
  chatIn?.addEventListener('input', () => { state.chatDraft = chatIn.value; });
  chatIn?.addEventListener('keydown', e => {
    if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); sendChat(); }
  });
  chatIn?.addEventListener('paste', async (e) => {
    const files = Array.from(e.clipboardData?.files || []);
    if (files.length) { e.preventDefault(); await uploadChatFiles(files, false); }
  });

  const threadIn = document.getElementById('threadIn');
  threadIn?.addEventListener('input', () => { state.threadDraft = threadIn.value; });
  threadIn?.addEventListener('keydown', e => {
    if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); sendThreadReply(); }
  });
  threadIn?.addEventListener('paste', async (e) => {
    const files = Array.from(e.clipboardData?.files || []);
    if (files.length) { e.preventDefault(); await uploadChatFiles(files, true); }
  });

  document.getElementById('chatSearchIn')?.addEventListener('keydown', e => {
    if (e.key === 'Enter') { state.chatQuery = e.target.value; render(); }
  });
  document.getElementById('ephIn')?.addEventListener('keydown', e => { if (e.key === 'Enter') sendEph(); });
  const msgList = document.getElementById('chatMsgList');
  if (msgList && !state.editingMsgId) msgList.scrollTop = msgList.scrollHeight;
  const tList = document.getElementById('threadMsgList');
  if (tList && !state.editingMsgId) tList.scrollTop = tList.scrollHeight;
  if (state.call.active) renderCallStreams();
  if (peer && !fromMemory) refreshDirectHistory(peer);
}

// Delegated handler for all chat message actions (avoids JSON-in-HTML-attribute quoting issues)
document.addEventListener('click', (ev) => {
  const pop = document.getElementById('emojiPickerPopup');
  if (pop && pop.style.display === 'block' && !pop.contains(ev.target) && !ev.target.closest('[data-chat-action="emoji-picker"]')) {
    pop.style.display = 'none';
  }
  const btn = ev.target.closest('[data-chat-action]');
  if (!btn) return;
  const act = btn.dataset.chatAction;
  const msgId = btn.dataset.msg;
  if (act === 'react') {
    toggleChatReaction(msgId, btn.dataset.emoji, btn.dataset.added === 'true');
  } else if (act === 'emoji-picker') {
    ev.stopPropagation();
    openEmojiPicker(msgId, btn);
  } else if (act === 'open-thread') {
    openThreadPanel(msgId);
  } else if (act === 'pin') {
    toggleChatPin(msgId, btn.dataset.pinned === 'true');
  } else if (act === 'edit') {
    preserveDraftAndRender(() => { state.editingMsgId = msgId; });
  } else if (act === 'cancel-edit') {
    preserveDraftAndRender(() => { state.editingMsgId = null; });
  } else if (act === 'save-edit') {
    saveChatEdit(msgId, btn.dataset.chan);
  } else if (act === 'del') {
    const ch = btn.dataset.chan;
    openConfirmModal('Delete Message', state.dm ? "Hide this message in the conversation? The encrypted original remains stored." : `Delete this message for everyone in #${ch}?`, 'Delete', () => deleteChatMsg(msgId, ch));
  } else if (act === 'rsvp') {
    const m = window._chatMsgsMap?.get(msgId);
    if (m?.calendar_invite) rsvpInvite(m.calendar_invite, btn.dataset.status);
  } else if (act === 'jump-chan') {
    if (!state.dm) state.channel = btn.dataset.chan;
    state.chatQuery = '';
    state.activeThreadId = btn.dataset.thread || null;
    render();
  }
});

function openEmojiPicker(msgId, anchorEl) {
  let pop = document.getElementById('emojiPickerPopup');
  if (!pop) {
    pop = document.createElement('div');
    pop.id = 'emojiPickerPopup';
    pop.className = 'emoji-picker-popup';
    document.body.appendChild(pop);
  }
  pop.innerHTML = `
    <div class="emoji-grid">
      ${PICKER_EMOJIS.map(em => `<button type="button" class="emoji-btn" data-pick-emoji="${esc(em)}">${em}</button>`).join('')}
    </div>
    <div class="row">
      <input id="customEmojiIn" placeholder="Type/paste any emoji..." maxlength="16" class="u-5e0faad2" />
      <button type="button" class="sm primary" id="customEmojiGo">React</button>
    </div>`;
  const rect = anchorEl.getBoundingClientRect();
  const top = rect.bottom + 6 + 240 > window.innerHeight ? Math.max(8, rect.top - 235) : rect.bottom + 6;
  pop.style.left = `${Math.max(8, Math.min(rect.left - 120, window.innerWidth - 280))}px`;
  pop.style.top = `${top}px`;
  pop.style.display = 'block';

  pop.querySelectorAll('[data-pick-emoji]').forEach(b => {
    b.onclick = () => {
      pop.style.display = 'none';
      toggleChatReaction(msgId, b.dataset.pickEmoji, true);
    };
  });
  const submitCustom = () => {
    const val = document.getElementById('customEmojiIn').value.trim();
    if (!val) return;
    pop.style.display = 'none';
    toggleChatReaction(msgId, val, true);
  };
  document.getElementById('customEmojiGo').onclick = submitCustom;
  const inp = document.getElementById('customEmojiIn');
  inp.onkeydown = (e) => {
    if (e.key === 'Enter') { e.preventDefault(); submitCustom(); }
    if (e.key === 'Escape') pop.style.display = 'none';
  };
  setTimeout(() => inp.focus(), 0);
}

function preserveDraftAndRender(fn) {
  const inp = document.getElementById('chatIn');
  if (inp) state.chatDraft = inp.value;
  const tinp = document.getElementById('threadIn');
  if (tinp) state.threadDraft = tinp.value;
  fn();
  return render();
}

function openThreadPanel(msgId) {
  markChannelNotifsRead(state.space, state.channel, msgId);
  preserveDraftAndRender(() => {
    state.activeThreadId = msgId;
  }).then(() => document.getElementById('threadIn')?.focus());
}

function closeThreadPanel() {
  preserveDraftAndRender(() => {
    state.activeThreadId = null;
    state.threadDraft = '';
    state.threadAttachments = [];
    state.threadAlsoChannel = false;
  });
}

async function handleChatFileDrop(ev, compEl, isThread = false) {
  ev.preventDefault();
  compEl.classList.remove('drag-over');
  const files = Array.from(ev.dataTransfer?.files || []);
  if (files.length) await uploadChatFiles(files, isThread);
}

async function uploadChatFiles(fileList, isThread = false) {
  const inp = document.getElementById('chatIn');
  if (inp) state.chatDraft = inp.value;
  const tinp = document.getElementById('threadIn');
  if (tinp) state.threadDraft = tinp.value;
  const files = Array.from(fileList || []);
  const targetArr = isThread ? state.threadAttachments : state.chatAttachments;
  if (state.dm) {
    if (files.length !== 1 || files[0].size > 8388608) return toast('Select one file up to 8 MiB',true);
    targetArr.splice(0,targetArr.length,{file:files[0],name:files[0].name,is_image:files[0].type.startsWith('image/')});
    return render();
  }
  for (const f of files) {
    const safeName = (f.name || `paste-${Date.now()}.png`).replace(/[/\\]/g, '_');
    const path = `chat-uploads/${state.channel}/${Date.now()}-${safeName}`;
    try {
      await uploadBytesToPath(path, f.type || 'application/octet-stream', f, null);
      const is_image = (f.type || '').startsWith('image/') || /\.(png|jpe?g|webp|gif)$/i.test(safeName);
      targetArr.push({ path, name: safeName, is_image, size: f.size });
      toast(`Encrypted & attached ${safeName}`);
    } catch (e) { toast(`Upload failed: ${e.message}`, true); }
  }
  await render();
  document.getElementById(isThread ? 'threadIn' : 'chatIn')?.focus();
}

// Ordinary writes also produce one local projection, even if the remote
// echo races the POST response. Reload only when the local stream is down.
function afterChatWrite() {
  if (state.ws?.readyState !== WebSocket.OPEN || state.chatQuery || !currentView.messages) return render();
  return refreshChatView(state.dm);
}

async function saveChatEdit(msgId, channelId) {
  const box = document.getElementById(`editMsgBox-${msgId}`);
  if (!box) return;
  try {
    if (state.dm) return await directAction(msgId,{kind:'edit'},box.value);
    await api(`/api/spaces/${encodeURIComponent(state.space)}/messages/${encodeURIComponent(msgId)}/edit`, {
      method: 'POST', body: JSON.stringify({ channel_id: channelId, body_md: box.value })
    });
    state.editingMsgId = null;
    afterChatWrite();
  } catch (e) { toast(e.message, true); }
}

async function deleteChatMsg(msgId, channelId) {
  try {
    if (state.dm) return await directAction(msgId,{kind:'delete'});
    await api(`/api/spaces/${encodeURIComponent(state.space)}/messages/${encodeURIComponent(msgId)}?channel=${encodeURIComponent(channelId)}`, { method: 'DELETE' });
    if (state.activeThreadId === msgId) state.activeThreadId = null;
    afterChatWrite(); toast('Message deleted');
  } catch (e) { toast(e.message, true); }
}

async function toggleChatReaction(msgId, emoji, added) {
  const m = window._chatMsgsMap?.get(msgId);
  const existing = (m?.reactions || []).find(([em]) => em === emoji);
  const alreadyMine = existing ? existing[1].includes(state.me.user_id) : false;
  const finalAdded = added && !alreadyMine;
  try {
    if (state.dm) return await directAction(msgId,{kind:'react',emoji,added:finalAdded});
    await api(`/api/spaces/${encodeURIComponent(state.space)}/messages/${encodeURIComponent(msgId)}/react`, {
      method: 'POST', body: JSON.stringify({ channel_id: m?.channel_id || state.channel, emoji, added: finalAdded })
    });
    afterChatWrite();
  } catch (e) { toast(e.message, true); }
}

async function toggleChatPin(msgId, pinned) {
  const m = window._chatMsgsMap?.get(msgId);
  try {
    if (state.dm) return await directAction(msgId,{kind:'pin',pinned});
    await api(`/api/spaces/${encodeURIComponent(state.space)}/messages/${encodeURIComponent(msgId)}/pin`, {
      method: 'POST', body: JSON.stringify({ channel_id: m?.channel_id || state.channel, pinned })
    });
    afterChatWrite(); toast(pinned ? 'Message pinned' : 'Unpinned');
  } catch (e) { toast(e.message, true); }
}

async function openPinnedMessagesModal() {
  const pinned = state.dm ? [...window._chatMsgsMap.values()].filter(m=>m.pinned) : await api(`/api/spaces/${encodeURIComponent(state.space)}/messages/pinned?channel=${encodeURIComponent(state.channel)}`);
  openModal(`
    <div class="row u-row-between u-mb-10">
      <h3 class="u-m-0">📌 Pinned Messages — ${esc(state.dm ? resolveName(state.dm) : "#"+state.channel)}</h3>
      <button class="sm" data-ui-click="[&quot;closeModal&quot;]">✕</button>
    </div>
    ${pinned.map(m => `
      <div class="msg-item u-mb-8">
        <div class="row u-row-between">
          <b>${esc(resolveName(m.author_id))}</b>
          <span class="mono muted">${new Date(m.timestamp_ms).toLocaleString()}</span>
        </div>
        <div class="u-mt-4">${renderMarkdown(m.body_md, '')}</div>
      </div>`).join('') || '<div class="muted">No pinned messages.</div>'}`);
}

function openEditTopicModal() {
  const cur = window._curChan || { name: state.channel, topic: '' };
  window._editTopicChanName = cur.name;
  openModal(`
    <h3>Edit Topic — #${esc(cur.name)}</h3>
    <label class="field-label">Topic</label>
    <input id="etTopic" value="${esc(cur.topic || '')}" placeholder="Channel topic..." autofocus />
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitEditTopic&quot;]">Save Topic</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}
async function submitEditTopic() {
  const chanName = window._editTopicChanName || state.channel;
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/channels`, {
      method: 'POST', body: JSON.stringify({ channel_id: state.channel, name: chanName, topic: document.getElementById('etTopic').value.trim() })
    });
    closeModal(); render(); toast('Topic updated');
  } catch (e) { toast(e.message, true); }
}

function openCreateChannelModal() {
  openModal(`
    <h3>Create Channel</h3>
    <label class="field-label">Channel Name</label>
    <input id="ncName" placeholder="design-review" autofocus />
    <label class="field-label">Topic</label>
    <input id="ncTopic" placeholder="Optional channel topic" />
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitCreateChannel&quot;]">Create Channel</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
  document.getElementById('ncName').addEventListener('keydown', e => { if (e.key === 'Enter') submitCreateChannel(); });
}
async function submitCreateChannel() {
  const name = document.getElementById('ncName').value.trim();
  if (!name) return;
  const id = name.toLowerCase().replace(/[^a-z0-9-_]/g, '-');
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/channels`, {
      method: 'POST', body: JSON.stringify({ channel_id: id, name, topic: document.getElementById('ncTopic').value.trim() })
    });
    chooseDirect(null);
    state.channel = id;
    state.activeThreadId = null;
    closeModal(); render(); toast(`Created #${name}`);
  } catch (e) { toast(e.message, true); }
}

function formatMessageWithAttachments(text, atts) {
  const spHref = state.space === state.me.user_id ? 'me' : state.space;
  const attLines = atts.map(a =>
    a.is_image
      ? `![${a.name}](${encodeURI(a.path)})`
      : `[📎 ${a.name} (${a.size} B)](#/${spHref}/folder/${encodeURIComponent(a.path)})`
  );
  return [text, ...attLines].filter(Boolean).join('\n');
}

async function sendChat() {
  if (state.dm) return sendDirectChat(false);
  const inp = document.getElementById('chatIn');
  const text = (inp?.value || state.chatDraft || '').trim();
  if (!text && !state.chatAttachments.length) return;
  const body_md = formatMessageWithAttachments(text, state.chatAttachments);
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/messages`, {
      method: 'POST', body: JSON.stringify({ channel_id: state.channel, body_md })
    });
    const current = document.getElementById('chatIn');
    if (!current || state.dm || current.value.trim() !== text) return;
    current.value = '';
    state.chatDraft = '';
    state.chatAttachments = [];
    afterChatWrite();
  } catch (e) { toast(e.message, true); }
}

async function sendThreadReply() {
  if (state.dm) return sendDirectChat(true);
  if (!state.activeThreadId) return;
  const inp = document.getElementById('threadIn');
  const text = (inp?.value || state.threadDraft || '').trim();
  if (!text && !state.threadAttachments.length) return;
  const body_md = formatMessageWithAttachments(text, state.threadAttachments);
  const also = !!document.getElementById('threadAlsoChk')?.checked;
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/messages`, {
      method: 'POST',
      body: JSON.stringify({
        channel_id: state.channel,
        body_md,
        reply_to: state.activeThreadId,
        also_send_to_channel: also,
      })
    });
    const current = document.getElementById('threadIn');
    if (!current || state.dm || current.value.trim() !== text) return;
    current.value = '';
    state.threadDraft = '';
    state.threadAttachments = [];
    state.threadAlsoChannel = false;
    await afterChatWrite();
    document.getElementById('threadIn')?.focus();
  } catch (e) { toast(e.message, true); }
}
async function sendEph() {
  const inp = document.getElementById('ephIn');
  if (!inp?.value.trim()) return;
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/ephemeral`, {
      method: 'POST', body: JSON.stringify({ room: state.channel, body: inp.value })
    });
    const current = document.getElementById('ephIn');
    if (current && current.value === inp.value) current.value = '';
    afterChatWrite();
  } catch (e) { toast(e.message, true); }
}
async function wipeEph() {
  await api(`/api/spaces/${encodeURIComponent(state.space)}/ephemeral?room=${encodeURIComponent(state.channel)}`, { method: 'DELETE' });
  render();
}

function openChatInviteModal() {
  const start = toLocalDatetimeInput(new Date(Date.now() + 3600000));
  const end = toLocalDatetimeInput(new Date(Date.now() + 7200000));
  openModal(`
    <h3>Send E2EE Calendar Invite in #${esc(state.channel)}</h3>
    <label class="field-label">Title</label><input id="ciTitle" placeholder="Design Review" autofocus />
    <div class="split">
      <div><label class="field-label">Start</label><input id="ciStart" type="datetime-local" value="${start}" /></div>
      <div><label class="field-label">End</label><input id="ciEnd" type="datetime-local" value="${end}" /></div>
    </div>
    <label class="field-label">Location</label><input id="ciLoc" placeholder="Encrypted Call" />
    <label class="field-label">Remind me</label>${reminderSelectHtml('ciRemind', 30)}
    <label class="field-label">Description</label><textarea id="ciDesc" rows="3"></textarea>
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitChatInvite&quot;]">Send Invite</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}
async function submitChatInvite() {
  const title = document.getElementById('ciTitle').value.trim();
  if (!title) return;
  const start_ms = new Date(document.getElementById('ciStart').value).getTime();
  const end_ms = new Date(document.getElementById('ciEnd').value).getTime();
  const location = document.getElementById('ciLoc').value;
  const description = document.getElementById('ciDesc').value;
  const reminder_minutes = Number(document.getElementById('ciRemind')?.value ?? 30);
  const invite_uid = (crypto.randomUUID ? crypto.randomUUID() : String(Date.now()));
  const tz = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  const spaceObj = state.space.startsWith('t1') ? { kind: 'team', id: state.space } : { kind: 'personal', id: state.space };
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/calendar`, {
      method: 'POST',
      body: JSON.stringify({ event_id: invite_uid, invite_uid, title, start_ms, end_ms, timezone: tz, reminder_minutes, location, description })
    });
    await api(`/api/spaces/${encodeURIComponent(state.space)}/messages`, {
      method: 'POST',
      body: JSON.stringify({
        channel_id: state.channel,
        body_md: `Shared calendar invite: **${title}**`,
        calendar_invite: { invite_uid, title, start_ms, end_ms, timezone: tz, rrule: null, reminder_minutes, location, description, organizer_user_id: state.me.user_id, source_space_id: spaceObj }
      })
    });
    closeModal(); render(); toast('Calendar invite sent');
  } catch (e) { toast(e.message, true); }
}
async function rsvpInvite(invite, status) {
  try {
    await api('/api/calendar/rsvp', { method: 'POST', body: JSON.stringify({ invite, status, notify_source: true }) });
    toast(`RSVP "${status}" saved${status !== 'declined' ? ' & added to Personal Calendar' : ''}`);
  } catch (e) { toast(e.message, true); }
}

// WebRTC calls
async function startEphemeralCall(withVideo) {
  try {
    if (!navigator.mediaDevices?.getUserMedia) return toast('WebRTC requires https:// or http://localhost', true);
    const keyInfo = await api(`/api/spaces/${encodeURIComponent(state.space)}/call/key?room=${encodeURIComponent(state.channel)}`);
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true, video: withVideo });
    state.call = {
      active: true, teamId: state.space, room: state.channel,
      sframeFp: `ep${keyInfo.epoch}:${keyInfo.sframe_key_b64.slice(0, 8)}`,
      localStream: stream, peers: new Map(), micMuted: false, camOff: !withVideo,
    };
    await sendCallSignal({ type: 'join' });
    render(); toast('Joined E2EE ephemeral WebRTC call');
  } catch (e) { toast('Call failed: ' + e.message, true); }
}
async function sendCallSignal(signal) {
  if (!state.call.active) return;
  await api(`/api/spaces/${encodeURIComponent(state.call.teamId)}/call/signal`, { method: 'POST', body: JSON.stringify({ room: state.call.room, signal }) });
}
function getOrCreatePeer(peerUid) {
  let entry = state.call.peers.get(peerUid);
  if (entry) return entry;
  const pc = new RTCPeerConnection({ iceServers: [{ urls: 'stun:stun.l.google.com:19302' }] });
  const remoteStream = new MediaStream();
  state.call.localStream?.getTracks().forEach(t => pc.addTrack(t, state.call.localStream));
  pc.ontrack = (ev) => { ev.streams[0]?.getTracks().forEach(t => remoteStream.addTrack(t)); renderCallStreams(); };
  pc.onicecandidate = (ev) => { if (ev.candidate) sendCallSignal({ type: 'ice', to: peerUid, candidate: ev.candidate }); };
  entry = { pc, stream: remoteStream };
  state.call.peers.set(peerUid, entry);
  return entry;
}
async function handleInboundWebRtcSignal(teamId, msg) {
  if (!state.call.active || state.call.teamId !== teamId || state.call.room !== msg.room || msg.from === state.me.user_id) return;
  const sig = msg.signal;
  if (!sig || (sig.to && sig.to !== state.me.user_id)) return;
  if (sig.type === 'join') {
    const { pc } = getOrCreatePeer(msg.from);
    const offer = await pc.createOffer(); await pc.setLocalDescription(offer);
    await sendCallSignal({ type: 'offer', to: msg.from, sdp: offer });
  } else if (sig.type === 'offer') {
    const { pc } = getOrCreatePeer(msg.from);
    await pc.setRemoteDescription(new RTCSessionDescription(sig.sdp));
    const answer = await pc.createAnswer(); await pc.setLocalDescription(answer);
    await sendCallSignal({ type: 'answer', to: msg.from, sdp: answer });
  } else if (sig.type === 'answer') {
    await getOrCreatePeer(msg.from).pc.setRemoteDescription(new RTCSessionDescription(sig.sdp));
  } else if (sig.type === 'ice' && sig.candidate) {
    try { await getOrCreatePeer(msg.from).pc.addIceCandidate(new RTCIceCandidate(sig.candidate)); } catch (_) {}
  } else if (sig.type === 'leave') {
    const entry = state.call.peers.get(msg.from);
    if (entry) { entry.pc.close(); state.call.peers.delete(msg.from); renderCallStreams(); }
  }
}
function renderCallStreams() {
  const grid = document.getElementById('callGrid');
  if (!grid || !state.call.active) return;
  grid.innerHTML = '';
  const addTile = (label, stream, muted) => {
    const tile = document.createElement('div'); tile.className = 'call-tile';
    const v = document.createElement('video'); v.autoplay = true; v.playsInline = true; v.muted = muted; v.srcObject = stream;
    const lbl = document.createElement('div'); lbl.className = 'call-label'; lbl.textContent = label;
    tile.appendChild(v); tile.appendChild(lbl); grid.appendChild(tile);
  };
  if (state.call.localStream) addTile(`${state.me.display_name} (You)`, state.call.localStream, true);
  for (const [uid, entry] of state.call.peers.entries()) addTile(resolveName(uid), entry.stream, false);
}
function toggleMic() { state.call.micMuted = !state.call.micMuted; state.call.localStream?.getAudioTracks().forEach(t => { t.enabled = !state.call.micMuted; }); render(); }
function toggleCam() { state.call.camOff = !state.call.camOff; state.call.localStream?.getVideoTracks().forEach(t => { t.enabled = !state.call.camOff; }); render(); }
async function shareScreen() {
  try {
    const scr = await navigator.mediaDevices.getDisplayMedia({ video: true });
    const track = scr.getVideoTracks()[0];
    for (const { pc } of state.call.peers.values()) {
      const sender = pc.getSenders().find(s => s.track?.kind === 'video');
      if (sender) await sender.replaceTrack(track); else pc.addTrack(track, scr);
    }
    toast('Sharing screen E2EE over WebRTC');
  } catch (e) { toast('Screen share cancelled: ' + e.message, true); }
}
async function hangupCall() {
  await sendCallSignal({ type: 'leave' }).catch(() => {});
  state.call.localStream?.getTracks().forEach(t => t.stop());
  for (const { pc } of state.call.peers.values()) pc.close();
  state.call = { active: false, teamId: null, room: null, sframeFp: '', localStream: null, peers: new Map(), micMuted: false, camOff: false };
  render();
}

// ============================================================================
// 2. TASK TRACKER (KANBAN + ADVANCED SEARCH & BULK ACTIONS + ASSIGNEES + DELETE)
// ============================================================================

function memberOptionsHtml(selectedUid, includeAnyAndUnassigned = false) {
  let html = '';
  if (includeAnyAndUnassigned) {
    html += `<option value="" ${!selectedUid ? 'selected' : ''}>Any assignee</option>`;
    html += `<option value="unassigned" ${selectedUid === 'unassigned' ? 'selected' : ''}>Unassigned</option>`;
  } else {
    html += `<option value="" ${!selectedUid ? 'selected' : ''}>Unassigned</option>`;
  }
  for (const m of state.spaceMembers) {
    html += `<option value="${esc(m.user_id)}" ${selectedUid === m.user_id ? 'selected' : ''}>${esc(m.display_name)}</option>`;
  }
  return html;
}

function issueLabel(key) {
  return key.startsWith('cf:') ? key.slice(3) : ISSUE_LABELS[key];
}
function issueFields(rows,ws) {
  const names = new Set(ws?.issue_fields || []);
  for (const item of rows) for (const [key] of item.custom_fields || []) names.add(key);
  names.delete(ISSUE_DUE);
  for (const key of state.issueList.columns) if (key.startsWith('cf:')) names.add(key.slice(3));
  return [...Object.keys(ISSUE_LABELS), ...Array.from(names).sort().map(name=>'cf:'+name)];
}

function mountIssueTools(el, fields, statuses, rows) {
  const tools = el.querySelector('#issueTools');
  const list = state.issueList;
  const views = combinedIssueViews();
  const draft = structuredClone(state.issueFilter.tree);
  const suggestions = new Map();
  function suggest(field,input) {
    if (!suggestions.has(field)) {
      const options = document.createElement('datalist');
      options.id = 'issueOptions'+suggestions.size;
      const values = new Set();
      for (const i of rows) {
        const raw = issueValue(i,field);
        for (const v of Array.isArray(raw) ? raw : [raw]) if (v) values.add(v);
        if (values.size >= 100) break;
      }
      for (const v of values) options.append(new Option(v,v));
      tools.append(options);
      suggestions.set(field,options.id);
    }
    input.setAttribute('list',suggestions.get(field));
  }
  const opts = (items,selected) => items.map(([id,name]) =>
    `<option value="${esc(id)}" ${id===selected?'selected':''}>${esc(name)}</option>`).join('');
  tools.innerHTML = `
    <div class="row-wrap">
      <strong>Advanced filters</strong>
      <select aria-label="Saved views" id="issueViews"><option value="">Saved views</option>
        ${issueViewOptions('')}</select>
      <input id="viewName" aria-label="View name" placeholder="Name this view" maxlength="80">
      <button class="sm" id="saveView">Save view</button>
      ${canWriteTeamIssueViews() ? '<button class="sm" id="saveTeamView">Save to team</button>' : ''}
      <button class="sm danger" id="removeView" hidden>Delete view</button>
      <details id="issueColumns"><summary>Columns (${list.columns.length})</summary>
        <div class="issue-checks">${fields.map((key,n)=>`<label><input type="checkbox" value="${n}"
          ${list.columns.includes(key)?'checked':''}> ${esc(issueLabel(key))}</label>`).join('')}</div>
      </details>
    </div>
    <form id="issueRules">
      <div id="rootGroup"></div>
      <div class="row-wrap">
        <button class="primary sm">Apply filters</button>
        <button type="button" class="sm" id="clearRules">Reset filters</button>
        <span class="muted">${window._bulkVisibleIds.length} of ${rows.length} issues</span>
      </div>
    </form>`;
  const find = id => tools.querySelector('#'+id);
  const form = find('issueRules');
  function redraw() {
    const root = find('rootGroup');
    root.replaceChildren();
    drawGroup(root,draft,0);
  }
  function button(parent,label,fn) {
    const b = document.createElement('button');
    b.type='button'; b.className='sm'; b.textContent=label; b.onclick=fn;
    parent.append(b);
    return b;
  }
  function select(parent,label,items,value,change) {
    const input = document.createElement('select');
    input.setAttribute('aria-label',label);
    if (!items.some(([key])=>key===value)) items.push([value,value]);
    input.innerHTML = opts(items,value);
    input.onchange = () => { change(input.value); redraw(); };
    parent.append(input);
  }
  function drawGroup(parent,group,depth) {
    const box = document.createElement('div');
    box.className = 'issue-group';
    parent.append(box);
    const bar = document.createElement('div');
    bar.className='row-wrap';
    box.append(bar);
    select(bar,'Match rules',[['AND','AND · all'],['OR','OR · any']],group.join,v=>group.join=v);
    const add = item => { group.children.push(item); redraw(); };
    button(bar,'+ Rule',()=>add(issueRule('status','=',statuses[0])));
    if (depth<8) button(bar,'+ Group',()=>add(issueGroup()));
    group.children.forEach((node,index)=>{
      const row = document.createElement('div');
      row.className='issue-rule';
      box.append(row);
      if (node.children) drawGroup(row,node,depth+1);
      else drawRule(row,node);
      button(node.children ? row.firstChild.firstChild : row,'×',()=>{
        group.children.splice(index,1); redraw();
      }).ariaLabel = node.children ? 'Remove group' : 'Remove rule';
    });
  }
  function drawRule(row,node) {
    const {field,op,values} = node;
    const date = ISSUE_DATES.includes(field);
    const people = ISSUE_PEOPLE.includes(field);
    const choices = people ? [['me','Me'], ...(field==='assignee_id'?[['unassigned','Unassigned']]:[]),
      ...state.spaceMembers.map(m=>[m.user_id,m.display_name])] :
      field==='status' ? statuses.map(s=>[s,s]) :
      field==='priority' ? ['Low','Medium','High'].map(p=>[p,p]) : null;
    const filterFields = [['any','Any field'], ...fields.map(k=>[k,issueLabel(k)])];
    select(row,'Field',filterFields,field,k=>{
      if (k==='any') return Object.assign(node,issueRule(k,'contains'));
      Object.assign(node,issueRule(k,'=',ISSUE_PEOPLE.includes(k)?'me':
        k==='status'?statuses[0]:k==='priority'?'Medium':''));
    });
    const ops = ['=','<>','one of'];
    if (field==='any') {
      ops.splice(0,2,'contains','does not contain');
    } else {
      if (!people) ops.push('>','<','>=','<=');
      if (!choices && !date) ops.push('contains');
    }
    select(row,'Comparison',ops.map(o=>[o,o]),op,v=>{
      node.op=v;
      if (v!=='one of') values.splice(1);
    });
    const group = document.createElement('div');
    group.className='rule-values';
    row.append(group);
    values.forEach((entry,n)=>{
      const line = document.createElement('div');
      line.className='row-wrap';
      group.append(line);
      if (date) select(line,'Date type',[
        ['literal','On date'],['days','Days ago'],['week','Beginning of week'],
        ['month','Beginning of month'],['year','Beginning of year']
      ],entry.mode,m=>{entry.mode=m; entry.value=m==='days'?'30':'';});
      if (choices) select(line,'Value',choices,entry.value,v=>entry.value=v);
      else if (['literal','days'].includes(entry.mode)) {
        const input = document.createElement('input');
        input.type = !date?'text':entry.mode==='days'?'number':'date';
        if (input.type==='number') { input.min=0; input.max=365000; }
        input.required = date || field==='any';
        if (field==='any') input.pattern = '.*\\S.*';
        input.placeholder = 'Value';
        if (field==='tags' || field.startsWith('cf:')) suggest(field,input);
        input.setAttribute('aria-label',entry.mode==='days'?'Days ago':'Value');
        input.value = entry.value;
        input.oninput = ()=>entry.value=input.value;
        line.append(input);
      }
      if (values.length>1) button(line,'−',()=>{values.splice(n,1); redraw();}).ariaLabel='Remove value';
    });
    if (op==='one of') button(group,'+ Value',()=>{
      values.push({mode:'literal',value:choices?.[0][0] || ''}); redraw();
    });
  }
  redraw();
  const picker = find('issueViews');
  const name = find('viewName');
  const matches = views.filter(v=>sameIssueViewSettings(v, state.issueFilter, list));
  const selected = matches.find(v=>v.key===state.savedIssueView) || matches[0];
  if (selected) {
    picker.value=selected.key;
    name.value=selected.name;
    find('removeView').hidden = selected.scope === 'team' && !canWriteTeamIssueViews();
  }
  const commit = () => { state.selectedIssues.clear(); saveIssuePrefs(); render(); };
  const apply = () => {
    if (!form.reportValidity()) return false;
    if (Array.from(form.querySelectorAll('.issue-group .issue-group')).some(g=>g.children.length===1)) {
      toast('Add a rule or remove the empty group',true); return false;
    }
    return {q:document.getElementById('iq').value,tree:draft};
  };
  form.onsubmit = e=>{
    e.preventDefault();
    const filter=apply();
    if (filter) {state.issueFilter=filter; commit();}
  };
  find('clearRules').onclick=()=>{state.issueFilter=DEFAULT_ISSUE_FILTER(); state.savedIssueView=''; commit();};
  picker.onchange=()=>{
    if (!picker.value) {name.value=''; find('removeView').hidden=true; state.savedIssueView=''; return;}
    const view=structuredClone(findIssueView(picker.value));
    if (!view) return;
    state.savedIssueView=view.key;
    state.issueFilter=view.filter; state.issueList=view.list; commit();
  };
  find('saveView').onclick=()=>{
    const title=name.value.trim();
    if (!title) {name.focus(); toast('Enter a view name',true); return;}
    const filter=apply();
    if (!filter) return;
    const view=structuredClone({name:title,filter,list});
    const local=state.issueViews;
    const index=local.findIndex(v=>v.name===title);
    const save=()=>{
      state.issueFilter=filter;
      if (index<0) local.push(view); else local[index]=view;
      state.savedIssueView='local:'+title;
      commit(); toast('View saved');
    };
    if (index<0) save();
    else openConfirmModal('Replace saved view',`Replace the settings for “${title}”?`,'Replace',save);
  };
  const saveTeam=find('saveTeamView');
  if (saveTeam) saveTeam.onclick=async()=>{
    const title=name.value.trim();
    if (!title) {name.focus(); toast('Enter a view name',true); return;}
    const filter=apply();
    if (!filter) return;
    const existing=(state.teamIssueViews||[]).find(v=>v.name===title);
    const save=async()=>{
      try {
        state.issueFilter=filter;
        const saved=await api(`/api/spaces/${encodeURIComponent(state.space)}/issue-views`,{
          method:'POST',
          body:JSON.stringify({view_id:existing?.view_id, name:title, filter, list})
        });
        await loadTeamIssueViews();
        state.savedIssueView='team:'+saved.view_id;
        commit(); toast('Team view saved');
      } catch (e) { toast(e.message || 'Could not save team view', true); }
    };
    if (!existing) await save();
    else openConfirmModal('Replace team view',`Replace the team settings for “${title}”?`,'Replace',save);
  };
  find('removeView').onclick=()=>{
    if (!selected) return;
    openConfirmModal('Delete saved view',
      `Delete “${selected.name}”? The issues will be kept.`,'Delete view',async()=>{
        if (state.board.view===selected.key || state.board.view===selected.name) state.board.view='';
        if (state.savedIssueView===selected.key) state.savedIssueView='';
        if (selected.scope==='team') {
          try {
            await api(`/api/spaces/${encodeURIComponent(state.space)}/issue-views/${encodeURIComponent(selected.view_id)}`,
              {method:'DELETE'});
            await loadTeamIssueViews();
          } catch (e) { toast(e.message || 'Could not delete team view', true); return; }
        } else {
          const index=state.issueViews.findIndex(v=>v.name===selected.name);
          if (index>=0) state.issueViews.splice(index,1);
        }
        commit();
      });
  };
  const columns=find('issueColumns');
  columns.onchange=e=>{
    const keys=Array.from(columns.querySelectorAll('input:checked'),c=>fields[+c.value]);
    if (!keys.length) {e.target.checked=true; toast('Keep at least one column',true); return;}
    list.columns=keys;
    if (!keys.includes(list.sort)) {list.sort=keys[0]; list.direction=1;}
    saveIssuePrefs();
    columns.querySelector('summary').textContent=`Columns (${keys.length})`;
    refreshTable();
  };
  function refreshTable() {
    const table = el.querySelector('#issueTable');
    const visible = issueRows(rows);
    table.querySelectorAll('[data-sort],td.issue-cell').forEach(cell=>cell.remove());
    const head = table.tHead.rows[0];
    list.columns.forEach(key=>{
      const th=document.createElement('th');
      th.dataset.sort=key;
      const active=list.sort===key;
      if (active) th.setAttribute('aria-sort',list.direction===1?'ascending':'descending');
      button(th,issueLabel(key)+(active?(list.direction===1?' ↑':' ↓'):''),()=>{
        list.direction=active?-list.direction:1; list.sort=key;
        saveIssuePrefs(); refreshTable();
      });
      head.insertBefore(th,head.lastElementChild);
    });
    const body=table.tBodies[0];
    if (!visible.length) body.rows[0].cells[0].colSpan=list.columns.length+2;
    const byId=new Map(Array.from(body.rows,row=>[row.dataset.issueId,row]));
    for (const i of visible) {
      const row=byId.get(i.issue_id);
      if (!row) continue;
      for (const key of list.columns) {
        const cell=document.createElement('td');
        cell.className='issue-cell';
        const value=issueDisplay(i,key) || '—';
        if (key==='status' || key==='priority') {
          const pill=document.createElement('span');
          pill.className='pill'+(value==='High'?' danger':'');
          pill.textContent=value; cell.append(pill);
        } else if (key==='tags') {
          for (const tag of i.tags) {
            const badge=document.createElement('span');
            badge.className='tag'; badge.textContent='#'+tag; cell.append(badge);
          }
        } else if (key===list.columns[0]) {
          const link=document.createElement('a');
          link.href=`#/${encodeURIComponent(state.space)}/issue/${encodeURIComponent(i.issue_id)}`;
          link.textContent=value; link.onclick=e=>e.preventDefault(); cell.append(link);
        } else cell.textContent=value;
        cell.onclick=()=>openIssueDetail(i.issue_id);
        row.insertBefore(cell,row.lastElementChild);
      }
      body.append(row);
    }
  }
  refreshTable();
}

async function renderIssues(el, snapshot) {
  if (state.issueSpace !== state.space) loadIssuePrefs();
  const [members, wsMeta, teamViews] = snapshot
    ? [state.spaceMembers, currentView.workspace, currentView.teamIssueViews || state.teamIssueViews || []]
    : await Promise.all([
      api(`/api/spaces/${encodeURIComponent(state.space)}/members`).catch(() => []),
      api(`/api/spaces/${encodeURIComponent(state.space)}/workspace`).catch(() => null),
      teamIssueSpace()
        ? api(`/api/spaces/${encodeURIComponent(state.space)}/issue-views`).catch(() => [])
        : Promise.resolve([]),
    ]);
  currentView.workspace = wsMeta;
  currentView.teamIssueViews = Array.isArray(teamViews) ? teamViews : [];
  state.teamIssueViews = currentView.teamIssueViews;
  state.spaceMembers = members;
  const cols = (wsMeta?.kanban_columns?.length ? wsMeta.kanban_columns : ['Backlog', 'In Progress', 'Review', 'Done']);
  window._activeKanbanCols = cols;

  if (state.activeIssueId) {
    await renderIssuePage(el, state.activeIssueId, cols);
    return;
  }

  const onBoard = state.issueView === 'kanban';
  const saved = onBoard && findIssueView(state.board.view);
  const quick = issueSearchState().q.trim();
  const savedQuery = saved ? saved.filter.q.trim() : '';
  const queries = [savedQuery, quick].filter(Boolean).map(q=>q.toLowerCase());
  const url = '/api/spaces/'+encodeURIComponent(state.space)+'/issues';
  const allRows = currentView.issues = snapshot ?? await api(url);
  const rows = queries.length ? allRows.filter(i=>queries.every(q=>issueQuickMatch(i,q))) : allRows;
  const now = Date.now();
  const issues = !onBoard ? issueRows(rows)
    : saved ? rows.filter(i=>issueMatches(i,saved.filter.tree,now)) : rows;
  const fields = state.issueView === 'search' ? issueFields(allRows,wsMeta) : [];
  const headerBar = `
    <div class="card row-wrap u-row-between">
      <div class="row">
        <button class="sm ${state.issueView === 'kanban' ? 'primary' : ''}" data-ui-click="[&quot;uiIssueView&quot;,&quot;kanban&quot;]">Kanban Board</button>
        <button class="sm ${state.issueView === 'search' ? 'primary' : ''}" data-ui-click="[&quot;uiIssueView&quot;,&quot;search&quot;]">List view</button>
      </div>
      ${onBoard ? `<select id="boardView" aria-label="Saved view" title="Filter cards using a saved list view">
        <option value="">All issues</option>
        ${issueViewOptions(saved?.key || '')}
      </select>` : ''}
      <div class="row u-flex-1 u-max-480">
        <input id="iq" aria-label="Quick search" placeholder="Quick search" value="${esc(quick)}" />
        <button class="sm" data-ui-click="[&quot;uiIssueSearch&quot;]">Search</button>
        ${quick ? `<button class="sm" data-ui-click="[&quot;uiClearIssueSearch&quot;]">Clear</button>` : ''}
        <button class="sm primary" data-ui-click="[&quot;openNewIssueModal&quot;]">+ New Issue</button>
      </div>
    </div>`;

  if (state.issueView === 'kanban') {
    el.innerHTML = headerBar + `
      <div class="kanban">
        ${cols.map((c, ci) => `
          <div class="col" data-status="${c}"
            data-ui-dragover="[&quot;uiDragOver&quot;,&quot;$el&quot;]"
            data-ui-dragleave="[&quot;uiDragLeave&quot;,&quot;$el&quot;]"
            data-ui-drop="[&quot;handleKanbanDrop&quot;,&quot;$event&quot;,&quot;${c}&quot;,&quot;$el&quot;]">
            <div class="row u-row-between u-mb-8">
              <b>${c}</b><span class="pill">${issues.filter(i => i.status === c).length}</span>
            </div>
            ${issues.filter(i => i.status === c).map(i => `
              <div class="card issue-card u-mb-8" ${issueDeadline(i)} draggable="true"
                data-ui-dragstart="[&quot;handleKanbanDragStart&quot;,&quot;$event&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;$el&quot;]"
                data-ui-dragend="[&quot;uiKanbanDragEnd&quot;,&quot;$el&quot;]"
                data-ui-click="[&quot;openIssueDetail&quot;,&quot;${esc(i.issue_id)}&quot;]">
                <div class="row u-row-between">
                  <span class="mono u-accent">${esc(i.issue_key)}</span>
                  <span class="pill ${i.priority === 'High' ? 'danger' : 'warn'}">${esc(i.priority)}</span>
                </div>
                <div class="u-my-4"><b>${esc(i.title)}</b></div>
                ${issueDue(i)?`<div class="issue-due">Due ${esc(issueDisplay(i,'due'))}</div>`:''}
                <div class="muted u-fs-12">${esc((i.description_md || '').slice(0, 90))}</div>
                <div class="u-mt-4">${i.tags.map(t => `<span class="tag">#${esc(t)}</span>`).join('')}</div>
                <div class="row u-efea1db0" data-ui-click="[&quot;uiNoop&quot;]" data-ui-stop="1">
                  <span class="muted u-fs-11-5">${i.assignee_id ? '👤 ' + esc(resolveName(i.assignee_id)) : 'Unassigned'}</span>
                  <div class="row">
                    ${ci > 0 ? `<button class="sm" data-ui-click="[&quot;moveIssue&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;${cols[ci - 1]}&quot;]">←</button>` : ''}
                    ${ci < cols.length - 1 ? `<button class="sm" data-ui-click="[&quot;moveIssue&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;${cols[ci + 1]}&quot;]">→</button>` : ''}
                  </div>
                </div>
              </div>`).join('')}
          </div>`).join('')}
      </div>`;
    el.querySelector('#boardView').onchange = e=>{
      state.board.view = e.target.value || '';
      saveIssuePrefs();
      render();
    };
  } else {
    // ADVANCED SEARCH & BULK ACTIONS VIEW
    const allIds = issues.map(i => i.issue_id);
    const allChecked = allIds.length > 0 && allIds.every(id => state.selectedIssues.has(id));
    const selCount = allIds.filter(id => state.selectedIssues.has(id)).length;

    el.innerHTML = headerBar + `
      <div class="card" id="issueTools"></div>
      ${selCount > 0 ? `
      <div class="card bulk-bar">
        <b>${selCount} selected</b>
        <select id="bulkStatus" class="u-w-140">
          <option value="">Set status...</option>
          ${cols.map(c => `<option value="${c}">${c}</option>`).join('')}
        </select>
        <button class="sm" data-ui-click="[&quot;runBulkStatus&quot;]">Apply Status</button>
        <select id="bulkPrio" class="u-w-140">
          <option value="">Set priority...</option>
          ${['Low', 'Medium', 'High'].map(p => `<option value="${p}">${p}</option>`).join('')}
        </select>
        <button class="sm" data-ui-click="[&quot;runBulkPriority&quot;]">Apply Priority</button>
        <select id="bulkAssignee" class="u-w-180">${memberOptionsHtml('', false)}</select>
        <button class="sm" data-ui-click="[&quot;runBulkAssignee&quot;]">Assign</button>
        <input id="bulkTag" placeholder="Add tag..." class="u-w-120" />
        <button class="sm" data-ui-click="[&quot;runBulkTag&quot;]">+ Tag</button>
        <button class="sm danger u-6d000617" data-ui-click="[&quot;confirmBulkDelete&quot;,${selCount}]">Delete Selected</button>
      </div>` : ''}
      <div class="card issue-scroll">
        <table id="issueTable">
          <thead>
            <tr>
              <th class="u-82b9d861"><input type="checkbox" ${allChecked ? 'checked' : ''} data-ui-change="[&quot;toggleSelectAllIssues&quot;,&quot;$checked&quot;]" class="u-w-auto" /></th>
              <th>Action</th>
            </tr>
          </thead>
          <tbody>
            ${issues.map(i => `
              <tr data-issue-id="${esc(i.issue_id)}" ${issueDeadline(i)}>
                <td><input type="checkbox" ${state.selectedIssues.has(i.issue_id) ? 'checked' : ''} data-ui-change="[&quot;toggleSelectIssue&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;$checked&quot;]" class="u-w-auto" /></td>
                <td><button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Delete Issue&quot;,&quot;Delete ${esc(i.issue_key)} (${esc(i.title)})?&quot;,&quot;Delete Issue&quot;,&quot;deleteSingleIssue&quot;,&quot;${esc(i.issue_id)}&quot;]">Delete</button></td>
              </tr>`).join('') || '<tr><td class="muted">No issues match the current filters.</td></tr>'}
          </tbody>
        </table>
      </div>`;
    window._bulkVisibleIds = allIds;
    mountIssueTools(el, fields, cols, rows);
    const view = currentView;
    for (const event of ['input','click']) el.querySelector('#issueRules').addEventListener(event,()=>view.editingFilters=true);

  }
  document.getElementById('iq')?.addEventListener('keydown', e => {
    if (e.key === 'Enter') uiIssueSearch();
  });
  updateDueColors();
  document.getElementById('bulkTag')?.addEventListener('keydown', e => {
    if (e.key === 'Enter') { e.preventDefault(); runBulkTag(); }
  });
}

function toggleSelectIssue(id, checked) {
  if (checked) state.selectedIssues.add(id); else state.selectedIssues.delete(id);
  render();
}
function toggleSelectAllIssues(checked) {
  for (const id of (window._bulkVisibleIds || [])) { if (checked) state.selectedIssues.add(id); else state.selectedIssues.delete(id); }
  render();
}
function selectedIssueIdsList() {
  const vis = new Set(window._bulkVisibleIds || []);
  return Array.from(state.selectedIssues).filter(id => vis.has(id));
}
async function executeBulkOp(bodyObj, label) {
  const issue_ids = selectedIssueIdsList();
  if (!issue_ids.length) return;
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/bulk`, {
      method: 'POST', body: JSON.stringify({ issue_ids, ...bodyObj })
    });
    if (bodyObj.action === 'delete') state.selectedIssues.clear();
    render();
    toast(`${label} (${issue_ids.length} issue(s))`);
  } catch (e) { toast(e.message, true); }
}
function runBulkStatus() { const v = document.getElementById('bulkStatus').value; if (v) executeBulkOp({ action: 'set_status', status: v }, `Set status to ${v}`); }
function runBulkPriority() { const v = document.getElementById('bulkPrio').value; if (v) executeBulkOp({ action: 'set_priority', priority: v }, `Set priority to ${v}`); }
function runBulkAssignee() { const v = document.getElementById('bulkAssignee').value; executeBulkOp({ action: 'set_assignee', assignee_id: v || null }, 'Updated assignee'); }
function runBulkTag() { const v = document.getElementById('bulkTag').value.trim(); if (v) executeBulkOp({ action: 'add_tag', tag: v }, `Added #${v}`); }
function confirmBulkDelete(count) {
  openConfirmModal('Delete Selected Issues', `Delete ${count} selected issue(s)? This emits signed E2EE delete events.`, 'Delete Issues',
    () => executeBulkOp({ action: 'delete' }, 'Deleted issues'));
}
async function deleteSingleIssue(issueId) {
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}`, { method: 'DELETE' });
    state.selectedIssues.delete(issueId);
    if (state.activeIssueId === issueId) {
      state.activeIssueId = null;
      state.activeIssueKey = null;
    }
    render();
    toast('Issue deleted');
  } catch (e) { toast(e.message, true); }
}

function handleKanbanDragStart(ev, issueId, cardEl) {
  state.dragIssueId = issueId;
  ev.dataTransfer.setData('text/plain', issueId);
  ev.dataTransfer.effectAllowed = 'move';
  setTimeout(() => cardEl.classList.add('dragging'), 0);
}
async function handleKanbanDrop(ev, newStatus, colEl) {
  ev.preventDefault();
  colEl.classList.remove('drag-over');
  const issueId = ev.dataTransfer.getData('text/plain') || state.dragIssueId;
  state.dragIssueId = null;
  if (issueId) await moveIssue(issueId, newStatus);
}
function openNewIssueModal() {
  openModal(`
    <h3>New Issue (${esc(spaceLabel(state.space))})</h3>
    <label class="field-label">Title</label><input id="niTitle" placeholder="Implement feature X" autofocus />
    <div class="split">
      <div><label class="field-label">Status</label>
        <select id="niStatus">${window._activeKanbanCols.map(c=>`<option>${esc(c)}</option>`).join('')}</select>
      </div>
      <div><label class="field-label">Priority</label>
        <select id="niPrio"><option>Low</option><option selected>Medium</option><option>High</option></select>
      </div>
    </div>
    <label class="field-label">Assignee</label>
    <select id="niAssignee">${memberOptionsHtml('', false)}</select>
    <label class="field-label" for="niDue">Due date and time (local)</label><input id="niDue" type="datetime-local">
    ${(currentView.workspace?.issue_fields || []).map((field,n)=>`
      <label class="field-label" for="niField${n}">${esc(field)}</label><input id="niField${n}" data-new-field="${esc(field)}">`).join('')}
    <label class="field-label">Tags (comma-separated)</label><input id="niTags" placeholder="backend, security" />
    <label class="field-label">Description (Markdown)</label><textarea id="niDesc" rows="5" placeholder="Details, links (#/me/folder/...), checklists..."></textarea>
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitNewIssue&quot;]">Create Issue</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}
async function submitNewIssue() {
  const title = document.getElementById('niTitle').value.trim();
  if (!title) return;
  const custom_fields = Array.from(document.querySelectorAll('[data-new-field]'))
    .filter(input=>input.value.trim() && input.dataset.newField!==ISSUE_DUE)
    .map(input=>[input.dataset.newField,input.value.trim()]);
  const due = document.getElementById('niDue');
  if (!due.reportValidity()) return;
  if (due.value) custom_fields.push([ISSUE_DUE,String(new Date(due.value).getTime())]);
  const assignee = document.getElementById('niAssignee').value || null;
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/issues`, {
      method: 'POST',
      body: JSON.stringify({
        title, status: document.getElementById('niStatus').value, priority: document.getElementById('niPrio').value,
        assignee_id: assignee, description_md: document.getElementById('niDesc').value,
        tags: document.getElementById('niTags').value.split(',').map(s => s.trim()).filter(Boolean), custom_fields,
      })
    });
    closeModal(); render(); toast('Issue created');
  } catch (e) { toast(e.message, true); }
}
async function moveIssue(issueId, newStatus) {
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}/field`, { method: 'POST', body: JSON.stringify({ field: 'status', value: newStatus }) });
    render();
  } catch (e) { toast(e.message, true); }
}
function openIssueDetail(issueId) {
  state.activeIssueId = issueId;
  state.issueEditingDesc = false;
  state.issueEditingTitle = false;
  render();
}

const LINK_REL_LABELS = {
  parent_of: { label: 'Parent of', cls: 'ok' },
  child_of: { label: 'Child of', cls: 'warn' },
  blocks: { label: 'Blocks', cls: 'danger' },
  blocked_by: { label: 'Blocked by', cls: 'danger' },
  references: { label: 'References', cls: '' },
};

function issueLinkHref(kind, targetId, metaJson) {
  const spHref = state.space === state.me.user_id ? 'me' : state.space;
  if (kind === 'issue') return `#/${spHref}/issue/${encodeURIComponent(targetId)}`;
  if (kind === 'git_commit') {
    let meta = {};
    try { meta = JSON.parse(metaJson || '{}'); } catch (_) {}
    return `#/${spHref}/git/${encodeURIComponent(meta.repo_name || '')}/commit/${encodeURIComponent(targetId)}`;
  }
  if (kind === 'file') return `#/${spHref}/folder/${encodeURIComponent(targetId)}`;
  if (kind === 'calendar_event') return `#/${spHref}/calendar/${encodeURIComponent(targetId)}`;
  return '#/';
}

function navigateToIssueLink(kind, targetId, metaJson) {
  if (kind === 'issue') {
    openIssueDetail(targetId);
  } else if (kind === 'git_commit') {
    let meta = {};
    try { meta = JSON.parse(metaJson || '{}'); } catch (_) {}
    state.tab = 'git';
    state.activeRepo = meta.repo_name || '';
    state.activeRepoView = 'commits';
    state.activeCommitOid = targetId;
    state.activePrId = null;
    state.activeBlobPath = null;
    render();
  } else if (kind === 'file') {
    state.tab = 'files';
    state.activeFolder = dirOf(targetId);
    state.activeFile = { path: targetId, mime_type: 'application/octet-stream', total_size: 0, is_live_doc: false };
    state.mdViewMode = 'read';
    state.textFileEditing = false;
    render();
  } else if (kind === 'calendar_event') {
    api('/api/calendar/merged').then(evs => {
      const ev = evs.find(x => x.event_id === targetId);
      if (ev) state.calDate = new Date(ev.start_ms);
      state.tab = 'calendar';
      render().then(() => { if (ev) openCalEventDetail(eventKey(ev)); });
    }).catch(e => toast(e.message, true));
  }
}

async function renderIssuePage(el, issueId, cols, snapshot) {
  let d;
  try {
    d = currentView.issue = snapshot ?? await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}`);
  } catch (e) {
    state.activeIssueId = null;
    state.activeIssueKey = null;
    el.innerHTML = `<div class="card"><div class="alert-banner">${esc(e.message)}</div><button class="sm" data-ui-click="[&quot;render&quot;]">← Back to Issues</button></div>`;
    return;
  }
  const i = d.issue;
  state.activeIssueId = i.issue_id;
  state.activeIssueKey = i.issue_key;
  syncHashFromState();

  const spHref = state.space === state.me.user_id ? 'me' : state.space;
  const issueHref = `#/${spHref}/issue/${i.issue_key}`;

  const manualLinksHtml = (d.links || []).map(l => {
    const rel = LINK_REL_LABELS[l.relation] || { label: l.relation, cls: '' };
    const icon = l.target_kind === 'issue' ? '🎫' : l.target_kind === 'git_commit' ? '🔀' : l.target_kind === 'file' ? '📄' : '📅';
    const targetForHref = l.target_kind === 'issue' ? l.target_label : l.target_id;
    const href = issueLinkHref(l.target_kind, targetForHref, l.target_meta_json);
    return `
      <div class="link-row">
        <a class="link-row-main" href="${esc(href)}" data-nav="${esc(href)}">
          <span class="pill ${rel.cls}">${esc(rel.label)}</span>
          <span>${icon}</span>
          <b class="mono u-accent">${esc(l.target_label)}</b>
          <span class="muted u-ellipsis">${esc(l.target_sublabel)}</span>
        </a>
        <button class="sm danger" title="Remove link" data-ui-click="[&quot;removeIssueLink&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;${esc(l.link_id)}&quot;]">×</button>
      </div>`;
  }).join('');

  const refPrs = d.referencing_prs || [];
  const prRepos = new Set(refPrs.map(p => p.repo_name));

  const referencingPrsHtml = refPrs.map(pr => {
    const href = `#/${spHref}/pr/${encodeURIComponent(pr.pr_key)}`;
    const stCls = pr.state === 'merged' ? 'ok' : (pr.state === 'open' ? 'warn' : 'danger');
    return `
      <a class="link-row" href="${esc(href)}" data-nav="${esc(href)}">
        <div class="row u-19fb48c1">
          <span class="pill ${stCls}">PR · ${esc(pr.state.toUpperCase())}</span>
          <span>🔀</span>
          <b class="mono u-accent">#${esc(pr.pr_key)}</b>
          <span class="u-ellipsis">${esc(pr.title)}</span>
          <span class="mono muted">(${esc(pr.repo_name)})</span>
        </div>
        <span class="muted u-fs-11-5">Pull Request</span>
      </a>`;
  }).join('');

  // If a PR in that repo already references this issue directly, link straight to the PR;
  // otherwise link to the commit(s) mentioning the issue.
  const autoGitHtml = (d.git_links || [])
    .filter(([repo]) => !prRepos.has(repo))
    .map(([repo, ref, oid]) => {
      const href = `#/${spHref}/git/${encodeURIComponent(repo)}/commit/${encodeURIComponent(oid)}`;
      return `
        <a class="link-row" href="${esc(href)}" data-nav="${esc(href)}">
          <div class="row u-minw-0">
            <span class="pill">Commit</span>
            <span>🔀</span>
            <b class="mono u-accent">${esc(repo)} @ ${esc(oid.slice(0, 10))}</b>
            <span class="mono muted">${esc(ref)}</span>
          </div>
          <span class="muted u-fs-11-5">auto-linked</span>
        </a>`;
    }).join('');

  el.innerHTML = `
    <div class="card file-topbar">
      <div class="row-wrap u-59eddc67">
        <button class="sm" data-ui-click="[&quot;uiBackToIssues&quot;]">← Back to Issues</button>
        <span class="pill ok mono u-fs-12-5">${esc(i.issue_key)}</span>
        ${state.issueEditingTitle ? `
          <input id="idTitle" value="${esc(i.title)}" autofocus class="u-a53c91a1" />
          <button class="sm primary" data-ui-click="[&quot;uiSaveIssueTitle&quot;,&quot;${esc(i.issue_id)}&quot;]">Save</button>
          <button class="sm" data-ui-click="[&quot;uiIssueEditTitle&quot;,false]">Cancel</button>
        ` : `
          <h3 class="u-a9aa07a5">${esc(i.title)}</h3>
          <button class="sm" data-ui-click="[&quot;uiIssueEditTitle&quot;,true]" title="Edit title">✎</button>
        `}
      </div>
      <div class="row-wrap">
        <button class="sm" data-ui-click="[&quot;uiCopy&quot;,&quot;${esc(issueHref)}&quot;,&quot;Copied #${esc(i.issue_key)} link&quot;]">Copy Link</button>
        <button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Delete Issue&quot;,&quot;Delete ${esc(i.issue_key)}?&quot;,&quot;Delete Issue&quot;,&quot;deleteSingleIssue&quot;,&quot;${esc(i.issue_id)}&quot;]">Delete</button>
      </div>
    </div>

    <div class="issue-page-grid">
      <div>
        <div class="card">
          <div class="row u-row-between u-mb-8">
            <h4 class="u-m-0">Description</h4>
            ${state.issueEditingDesc
              ? `<div class="row">
                  <button class="sm primary" data-ui-click="[&quot;saveIssueDesc&quot;,&quot;${esc(i.issue_id)}&quot;]">Save</button>
                  <button class="sm" data-ui-click="[&quot;uiIssueEditDesc&quot;,false]">Cancel</button>
                </div>`
              : `<button class="sm" data-ui-click="[&quot;uiIssueEditDesc&quot;,true]">✎ Edit</button>`}
          </div>
          ${state.issueEditingDesc ? `
            <textarea id="idDesc" rows="9" placeholder="Write Markdown description (supports #ENG-1, #PR-1, checklists, code blocks)...">${esc(i.description_md)}</textarea>
          ` : `
            <div class="md-preview u-e03758f5">
              ${i.description_md?.trim() ? renderMarkdown(i.description_md, '') : '<span class="muted">No description yet. Click Edit to add Markdown details.</span>'}
            </div>
          `}
        </div>

        <div class="card">
          <div class="row u-row-between u-mb-8">
            <h4 class="u-m-0">Links &amp; Relationships</h4>
            <button class="sm primary" data-ui-click="[&quot;openAddIssueLinkModal&quot;,&quot;${esc(i.issue_id)}&quot;]">+ Add Link</button>
          </div>
          ${manualLinksHtml}
          ${referencingPrsHtml}
          ${autoGitHtml}
          ${(!manualLinksHtml && !referencingPrsHtml && !autoGitHtml) ? '<div class="muted">No links yet. Link parent/child issues, references, commits, files, or calendar events.</div>' : ''}
        </div>

        <div class="card">
          <h4>Comments (${d.comments.length})</h4>
          <div class="u-b44e0289">
            ${d.comments.map(c => `
              <div class="msg-item">
                <div class="row u-row-between u-mb-4">
                  <b class="u-accent u-fs-12-5">${esc(resolveName(c.author_id))}</b>
                  <span class="mono muted u-fs-11">${new Date(c.timestamp_ms).toLocaleString()}</span>
                </div>
                <div>${renderMarkdown(c.body_md, '')}</div>
              </div>`).join('') || '<div class="muted">No comments yet.</div>'}
          </div>
          <textarea id="idComment" rows="3" placeholder="Add a comment (Markdown & #ENG-1 / #PR-1 supported · Ctrl+Enter to post)..."></textarea>
          <div class="row u-d764ff7b">
            <button class="sm primary" data-ui-click="[&quot;addIssueComment&quot;,&quot;${esc(i.issue_id)}&quot;]">Post Comment</button>
          </div>
        </div>
      </div>

      <div>
        <div class="card">
          <h4>Details</h4>
          <label class="field-label u-mt-0">Status</label>
          <select data-ui-change="[&quot;saveIssueField&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;status&quot;,&quot;$value&quot;]">${cols.map(c => `<option ${c === i.status ? 'selected' : ''}>${c}</option>`).join('')}</select>
          <label class="field-label">Priority</label>
          <select data-ui-change="[&quot;saveIssueField&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;priority&quot;,&quot;$value&quot;]">${['Low', 'Medium', 'High'].map(p => `<option ${p === i.priority ? 'selected' : ''}>${p}</option>`).join('')}</select>
          <label class="field-label">Assignee</label>
          <select data-ui-change="[&quot;uiSaveIssueAssignee&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;$value&quot;]">
            ${memberOptionsHtml(i.assignee_id || '', false)}
          </select>
          <div class="muted u-2b8e234e">
            <div>Reporter: <b>${esc(resolveName(i.reporter_id))}</b></div>
            <div>Created: <span class="mono">${new Date(i.created_at_ms).toLocaleString()}</span></div>
            <div>Updated: <span class="mono">${new Date(i.updated_at_ms).toLocaleString()}</span></div>
          </div>

          <label class="field-label">Tags</label>
          <div>${i.tags.map(t => `<span class="tag">#${esc(t)} <a href="#" data-ui-click="[&quot;toggleIssueTag&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;${esc(t)}&quot;,false]">×</a></span>`).join('') || '<span class="muted u-fs-12">None</span>'}</div>
          <div class="row u-mt-6">
            <input id="idNewTag" placeholder="Add tag..." />
            <button class="sm" data-ui-click="[&quot;uiAddIssueTag&quot;,&quot;${esc(i.issue_id)}&quot;]">+ Tag</button>
          </div>

          <div ${issueDeadline(i)}>
            <label class="field-label issue-due" for="issueDue">Due date and time (local)</label>
            <div class="row"><input type="datetime-local" id="issueDue" value="${issueDue(i)?toLocalDatetimeInput(new Date(issueDue(i))):''}">
              <button id="saveDue" class="sm">Save</button><button id="clearDue" class="sm">Clear</button></div>
          </div>
          <label class="field-label">Custom Fields</label>
          ${i.custom_fields.filter(([k])=>k!==ISSUE_DUE).map(([k, v]) => `<div class="row u-a665878d"><span class="mono"><b>${esc(k)}</b> = ${esc(v)}</span><button class="sm danger" data-ui-click="[&quot;setCustomField&quot;,&quot;${esc(i.issue_id)}&quot;,&quot;${esc(k)}&quot;,null]">×</button></div>`).join('')}
          <div class="row u-mt-6">
            <input id="cfKey" placeholder="Field" /><input id="cfVal" placeholder="Value" />
            <button class="sm" data-ui-click="[&quot;uiSetCustomFieldFromInputs&quot;,&quot;${esc(i.issue_id)}&quot;]">Set</button>
          </div>
        </div>

        <div class="card">
          <h4>Activity (${d.activity.length})</h4>
          <div class="muted u-fda853c7">
            ${d.activity.map(a => `<div class="u-mb-4">${new Date(a.timestamp_ms).toLocaleTimeString()} · <b>${esc(resolveName(a.author_id))}</b>: ${esc(a.summary)}</div>`).join('') || 'No activity yet.'}
          </div>
        </div>
      </div>
    </div>`;

  updateDueColors();
  const dueInput = el.querySelector('#issueDue');
  el.querySelector('#saveDue').onclick = ()=>{
    if (dueInput.reportValidity() && dueInput.value)
      setCustomField(i.issue_id,ISSUE_DUE,String(new Date(dueInput.value).getTime())).catch(e=>toast(e.message,true));
  };
  el.querySelector('#clearDue').onclick = ()=>setCustomField(i.issue_id,ISSUE_DUE,null).catch(e=>toast(e.message,true));
  el.querySelectorAll('[data-link-nav]').forEach(row => {
    row.onclick = () => navigateToIssueLink(row.dataset.kind, row.dataset.tid, row.dataset.meta);
  });
  document.getElementById('idTitle')?.addEventListener('keydown', e => {
    if (e.key === 'Enter' && !refAcState?.matches?.length) { e.preventDefault(); saveIssueField(i.issue_id, 'title', e.target.value.trim()); }
    if (e.key === 'Escape') { state.issueEditingTitle = false; render(); }
  });
  document.getElementById('idNewTag')?.addEventListener('keydown', e => {
    if (e.key === 'Enter' && !refAcState?.matches?.length) { e.preventDefault(); toggleIssueTag(i.issue_id, e.target.value.trim(), true); }
  });
  ['cfKey', 'cfVal'].forEach(id => {
    document.getElementById(id)?.addEventListener('keydown', e => {
      if (e.key === 'Enter' && !refAcState?.matches?.length) {
        e.preventDefault();
        setCustomField(i.issue_id, document.getElementById('cfKey').value.trim(), document.getElementById('cfVal').value.trim());
      }
    });
  });
  document.getElementById('idComment')?.addEventListener('keydown', e => {
    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') { e.preventDefault(); addIssueComment(i.issue_id); }
  });
}

async function openAddIssueLinkModal(issueId) {
  const [issues, files, repos, calEvents] = await Promise.all([
    api(`/api/spaces/${encodeURIComponent(state.space)}/issues`).catch(() => []),
    api(`/api/spaces/${encodeURIComponent(state.space)}/files`).catch(() => []),
    state.space.startsWith('t1') ? api(`/api/spaces/${encodeURIComponent(state.space)}/git/repos`).catch(() => []) : Promise.resolve([]),
    api('/api/calendar/merged').catch(() => []),
  ]);
  const otherIssues = issues.filter(x => x.issue_id !== issueId);
  const spaceCalEvents = calEvents.filter(e => e.space_id === state.space);
  window._linkModalData = { issueId, otherIssues, files, repos, spaceCalEvents };

  openModal(`
    <h3>Link Item to Issue</h3>
    <label class="field-label">Target Type</label>
    <select id="alKind" data-ui-change="[&quot;updateAddLinkModalKind&quot;]">
      <option value="issue">Issue</option>
      <option value="git_commit" ${repos.length ? '' : 'disabled'}>Git Commit</option>
      <option value="file">File</option>
      <option value="calendar_event">Calendar Entry</option>
    </select>
    <label class="field-label">Relationship</label>
    <select id="alRel">
      <option value="parent_of">Parent of (directional: this issue → target)</option>
      <option value="child_of">Child of (directional: target → this issue)</option>
      <option value="references">References (undirectional)</option>
      <option value="blocks">Blocks (directional)</option>
      <option value="blocked_by">Blocked by (directional)</option>
    </select>
    <div id="alTargetWrap" class="u-mt-8"></div>
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitAddIssueLink&quot;]">Add Link</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
  updateAddLinkModalKind();
}

async function updateAddLinkModalKind() {
  const kind = document.getElementById('alKind')?.value;
  const relSel = document.getElementById('alRel');
  const wrap = document.getElementById('alTargetWrap');
  const data = window._linkModalData;
  if (!wrap || !relSel || !data) return;

  if (kind === 'issue') {
    relSel.innerHTML = `
      <option value="parent_of">Parent of (directional: this issue → target)</option>
      <option value="child_of">Child of (directional: target → this issue)</option>
      <option value="references">References (undirectional)</option>
      <option value="blocks">Blocks (directional)</option>
      <option value="blocked_by">Blocked by (directional)</option>`;
    wrap.innerHTML = `
      <label class="field-label">Target Issue</label>
      <select id="alTargetId">
        ${data.otherIssues.map(x => `<option value="${esc(x.issue_id)}">${esc(x.issue_key)} — ${esc(x.title)} [${esc(x.status)}]</option>`).join('') || '<option value="">No other issues in workspace</option>'}
      </select>`;
  } else if (kind === 'git_commit') {
    relSel.innerHTML = `<option value="references">References (undirectional)</option>`;
    wrap.innerHTML = `
      <label class="field-label">Repository</label>
      <select id="alRepo" data-ui-change="[&quot;loadCommitsForLinkModal&quot;,&quot;$value&quot;]">
        ${data.repos.map(r => `<option value="${esc(r.repo_name)}">${esc(r.repo_name)}</option>`).join('')}
      </select>
      <label class="field-label">Recent Commit</label>
      <select id="alCommitPick" data-ui-change="[&quot;uiFillInput&quot;,&quot;alTargetId&quot;,&quot;$value&quot;]">
        <option value="">Loading commits...</option>
      </select>
      <label class="field-label">Or Commit Hash (OID)</label>
      <input id="alTargetId" class="mono" placeholder="40-char commit OID" />`;
    if (data.repos[0]) await loadCommitsForLinkModal(data.repos[0].repo_name);
  } else if (kind === 'file') {
    relSel.innerHTML = `<option value="references">References (undirectional)</option>`;
    wrap.innerHTML = `
      <label class="field-label">File</label>
      <select id="alTargetId">
        ${data.files.map(f => `<option value="${esc(f.path)}">${esc(f.path)}</option>`).join('') || '<option value="">No files in workspace</option>'}
      </select>`;
  } else if (kind === 'calendar_event') {
    relSel.innerHTML = `<option value="references">References (undirectional)</option>`;
    wrap.innerHTML = `
      <label class="field-label">Calendar Event</label>
      <select id="alTargetId">
        ${data.spaceCalEvents.map(ev => `<option value="${esc(ev.event_id)}">${esc(ev.title)} (${new Date(ev.start_ms).toLocaleString()})</option>`).join('') || '<option value="">No events in this workspace</option>'}
      </select>`;
  }
}

async function loadCommitsForLinkModal(repoName) {
  const sel = document.getElementById('alCommitPick');
  const inp = document.getElementById('alTargetId');
  if (!sel) return;
  try {
    const page = await api(`/api/spaces/${encodeURIComponent(state.space)}/git/${encodeURIComponent(repoName)}/commits?offset=0&limit=20`);
    const commits = page.commits || [];
    sel.innerHTML = commits.map(c => `<option value="${esc(c.oid)}">${esc(c.oid.slice(0, 10))} — ${esc(c.subject)}</option>`).join('') || '<option value="">No commits</option>';
    if (inp && commits[0]) inp.value = commits[0].oid;
  } catch (e) {
    sel.innerHTML = '<option value="">Failed to load commits</option>';
  }
}

async function submitAddIssueLink() {
  const data = window._linkModalData;
  if (!data) return;
  const target_kind = document.getElementById('alKind').value;
  const relation = document.getElementById('alRel').value;
  const target_id = document.getElementById('alTargetId')?.value?.trim();
  if (!target_id) return toast('Select or enter a target to link', true);
  const body = { relation, target_kind, target_id };
  if (target_kind === 'git_commit') {
    body.repo_name = document.getElementById('alRepo')?.value || '';
    body.ref_name = 'HEAD';
  }
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(data.issueId)}/links`, {
      method: 'POST', body: JSON.stringify(body)
    });
    closeModal();
    render();
    toast('Link added');
  } catch (e) { toast(e.message, true); }
}

async function removeIssueLink(issueId, linkId) {
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}/links/${encodeURIComponent(linkId)}`, { method: 'DELETE' });
    render();
    toast('Link removed');
  } catch (e) { toast(e.message, true); }
}

async function saveIssueField(issueId, field, value) {
  await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}/field`, { method: 'POST', body: JSON.stringify({ field, value }) });
  if (field === 'title') state.issueEditingTitle = false;
  render();
}
async function saveIssueDesc(issueId) {
  await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}/description`, { method: 'POST', body: JSON.stringify({ content: document.getElementById('idDesc').value }) });
  state.issueEditingDesc = false;
  toast('Description saved');
  render();
}
async function toggleIssueTag(issueId, tag, added) {
  if (!tag) return;
  await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}/tag`, { method: 'POST', body: JSON.stringify({ tag, added }) });
  render();
}
async function setCustomField(issueId, key, value) {
  if (!key) return;
  await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}/custom_field`, { method: 'POST', body: JSON.stringify({ key, value }) });
  render();
}
async function addIssueComment(issueId) {
  const box = document.getElementById('idComment');
  const body_md = box?.value.trim();
  if (!body_md) return;
  await api(`/api/spaces/${encodeURIComponent(state.space)}/issues/${encodeURIComponent(issueId)}/comment`, { method: 'POST', body: JSON.stringify({ body_md }) });
  render();
}

// ============================================================================
// 3. INTERACTIVE MERGED CALENDAR (MONTH GRID + PROPORTIONAL 24H WEEK TIMELINE)
// ============================================================================

function pad2(n) { return String(n).padStart(2, '0'); }
function toLocalDatetimeInput(d) {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}
function isSameDay(a, b) {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}
function startOfDay(d) {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
}
function isPastDay(d, now = new Date()) {
  return startOfDay(d) < startOfDay(now);
}
function defaultIssuePrefix(name) {
  const letters = String(name || '').replace(/[^A-Za-z]/g, '');
  return (letters.slice(0, 3) || 'TEAM').toUpperCase();
}

function layoutDayEvents(events, dayDate) {
  const dayStart = new Date(dayDate.getFullYear(), dayDate.getMonth(), dayDate.getDate(), 0, 0, 0, 0).getTime();
  const dayEnd = new Date(dayDate.getFullYear(),dayDate.getMonth(),dayDate.getDate()+1).getTime();
  const items = [];
  for (const e of events) {
    if (e.end_ms <= dayStart || e.start_ms >= dayEnd) continue;
    const s = Math.max(e.start_ms, dayStart);
    const end = Math.min(Math.max(e.end_ms, s + 900_000), dayEnd); // min 15m visible block
    const startMin = (s - dayStart) / 60_000;
    const endMin = (end - dayStart) / 60_000;
    items.push({ event: e, startMin, endMin, lane: 0, totalLanes: 1 });
  }
  items.sort((a, b) => a.startMin - b.startMin || b.endMin - a.endMin);
  // Interval lane assignment so concurrent events sit side-by-side cleanly
  const laneEnds = [];
  for (const it of items) {
    let placed = -1;
    for (let i = 0; i < laneEnds.length; i++) {
      if (laneEnds[i] <= it.startMin) { placed = i; laneEnds[i] = it.endMin; break; }
    }
    if (placed === -1) { placed = laneEnds.length; laneEnds.push(it.endMin); }
    it.lane = placed;
  }
  for (const it of items) {
    let maxLane = it.lane;
    for (const other of items) {
      if (other.startMin < it.endMin && other.endMin > it.startMin) {
        maxLane = Math.max(maxLane, other.lane);
      }
    }
    it.totalLanes = maxLane + 1;
  }
  return items;
}

function expandRecurringEvents(events, rangeStartMs, rangeEndMs) {
  const expanded = [];
  for (const e of events) {
    if (!e.rrule) {
      expanded.push(e);
      continue;
    }
    const dur = Math.max(0, e.end_ms - e.start_ms);
    let curStart = e.start_ms;
    let safety = 0;
    while (curStart <= rangeEndMs && safety++ < 400) {
      if (curStart + dur >= rangeStartMs) {
        expanded.push({ ...e, start_ms: curStart, end_ms: curStart + dur });
      }
      const d = new Date(curStart);
      if (e.rrule === 'FREQ=DAILY') d.setDate(d.getDate() + 1);
      else if (e.rrule === 'FREQ=WEEKLY') d.setDate(d.getDate() + 7);
      else if (e.rrule === 'FREQ=MONTHLY') d.setMonth(d.getMonth() + 1);
      else break;
      curStart = d.getTime();
    }
  }
  return expanded;
}

// Team and event IDs can be identical under two different local accounts.
function calendarKey(base, space) { return base+'|'+space; }
function eventKey(e) { return calendarKey(e.base ?? accountBase,e.space_id)+':'+e.event_id; }
function calendarSources() {
  return unlockedAccounts().flatMap(a=>accountSpaces(a).map(t=>({
    account:a, space:t.team_id, name:t.name || t.team_id, key:calendarKey(a.base,t.team_id),
    writable:t.team_id===a.user || ['write','admin'].includes(t.role)
  }))).map((c,i)=>({...c,color:SPACE_COLORS[i % SPACE_COLORS.length]}));
}
function redrawCalendar() {
  if (state.tab!=='calendar') return;
  syncHashFromState();
  if (currentView.calendar) renderCalendar(document.getElementById('content'),currentView.calendar);
  else render();
}
function calendarFilters(sources) {
  return unlockedAccounts().map(a=>`<div class="calendar-group">
    <strong title="${esc(accountLabel(a))}">${esc(a.name)} <small>${esc(a.server)}</small></strong>
    ${sources.filter(c=>c.account.base===a.base).map(c=>`<label>
      <input type="checkbox" class="u-w-auto" ${state.disabledCalendars.has(c.key)?'':'checked'}
        data-ui-change="${esc(JSON.stringify(['toggleCalSpace',c.key,'$checked']))}" />
      <span data-ui-bg="${c.color}" class="u-space-dot"></span>${esc(c.name)}</label>`).join('')}
    </div>`).join('');
}

async function renderCalendar(el, snapshot) {
  const view = currentView;
  const online = unlockedAccounts();
  if (!snapshot) {
    const grouped = online.length>1 ? await accountQuery('agenda') :
      {[accountBase]:await api('/api/calendar/merged')};
    if (state.tab!=='calendar' || currentView!==view) return;
    view.missingCalendars = online.filter(a=>!grouped[a.base]).map(a=>a.name);
    snapshot = online.flatMap(a=>(grouped[a.base] || []).map(e=>({...e,base:a.base})));
  }
  const sources = calendarSources();
  const byKey = new Map(sources.map(c=>[c.key,c]));
  const source = e => byKey.get(calendarKey(e.base,e.space_id));
  const label = e => accountLabel(source(e).account)+' · '+source(e).name;
  const detail = e => esc(JSON.stringify(['openCalEventDetail',eventKey(e)]));
  const evs = view.calendar = snapshot.filter(source);
  window._calEventsMap = new Map(evs.map(e=>[eventKey(e),e]));
  const baseVisible = evs.filter(e => !state.disabledCalendars.has(source(e).key));
  const scroll = document.getElementById('calWeekScroll')?.scrollTop;

  const cur = new Date(state.calDate);
  const rangeStartMs = new Date(cur.getFullYear(), cur.getMonth() - 1, 1).getTime();
  const rangeEndMs = new Date(cur.getFullYear(), cur.getMonth() + 2, 7).getTime();
  const visible = expandRecurringEvents(baseVisible, rangeStartMs, rangeEndMs).sort((a,b)=>a.start_ms-b.start_ms);
  const titleLabel = state.calView !== 'week'
    ? cur.toLocaleDateString(undefined, { month: 'long', year: 'numeric' })
    : (() => {
        const ws = new Date(cur); ws.setDate(ws.getDate() - ws.getDay());
        const we = new Date(ws); we.setDate(we.getDate() + 6);
        return `${ws.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })} – ${we.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' })}`;
      })();

  let gridHtml = '';
  const today = new Date();
  const dows = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];

  if (state.calView === 'agenda') {
    const start = new Date(cur.getFullYear(), cur.getMonth(), 1);
    const end = new Date(cur.getFullYear(), cur.getMonth()+1, 1);
    gridHtml = visible.filter(e=>e.end_ms>start && e.start_ms<end).map(e=>`
      <button class="account-item agenda-event" data-ui-click="${detail(e)}">
        <span class="u-space-dot" data-ui-bg="${source(e).color}"></span>
        <span>${esc(new Date(e.start_ms).toLocaleString())}</span>
        <b>${esc(e.title)}</b><small>${esc(label(e))}</small>
      </button>`).join('') || '<div class="muted">No visible events this month.</div>';
  } else if (state.calView === 'month') {
    const firstOfMonth = new Date(cur.getFullYear(), cur.getMonth(), 1);
    const startCell = new Date(firstOfMonth);
    startCell.setDate(startCell.getDate() - firstOfMonth.getDay());
    const cells = [];
    for (let i = 0; i < 42; i++) {
      const d = new Date(startCell);
      d.setDate(startCell.getDate() + i);
      const dayStart = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
      const dayEnd = new Date(d.getFullYear(),d.getMonth(),d.getDate()+1).getTime();
      const dayEvs = visible.filter(e => e.end_ms > dayStart && e.start_ms < dayEnd);
      const isoDay = `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
      const pastDay = isPastDay(d, today);
      cells.push(`
        <div class="cal-cell ${d.getMonth() !== cur.getMonth() ? 'other-month' : ''} ${isSameDay(d, today) ? 'today' : ''} ${pastDay ? 'past' : ''}"
          data-ui-click="[&quot;openCalEventModal&quot;,&quot;${isoDay}&quot;,10]">
          <span class="cal-day-num">${d.getDate()}</span>
          ${dayEvs.map(e => {
            const t = new Date(e.start_ms);
            const hm = `${pad2(t.getHours())}:${pad2(t.getMinutes())}`;
            const pastEv = e.end_ms <= today.getTime() ? ' past' : '';
            return `<div class="cal-chip${pastEv}" data-ui-bg="${source(e).color}"
              data-ui-click="${detail(e)}" title="${esc(label(e)+' · '+e.title)}" data-ui-stop="1">${hm} ${esc(e.title)}${online.length>1?` · ${esc(source(e).account.name)}`:''}</div>`;
          }).join('')}
        </div>`);
    }
    gridHtml = `<div class="cal-month-grid">${dows.map(d => `<div class="cal-dow">${d}</div>`).join('')}${cells.join('')}</div>`;
  } else {
    const weekStart = new Date(cur);
    weekStart.setDate(weekStart.getDate() - weekStart.getDay());
    const days = Array.from({ length: 7 }, (_, i) => {
      const d = new Date(weekStart); d.setDate(weekStart.getDate() + i); return d;
    });
    const hoursTicks = Array.from({ length: 24 }, (_, h) => `<div class="cal-hour-tick">${pad2(h)}:00</div>`).join('');
    const dayColumnsHtml = days.map(d => {
      const isoDay = `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
      const pastDay = isPastDay(d, today);
      const todayCol = isSameDay(d, today);
      const slots = Array.from({ length: 24 }, (_, h) => {
        const slotEnd = new Date(d.getFullYear(), d.getMonth(), d.getDate(), h + 1, 0, 0, 0);
        const pastSlot = pastDay || slotEnd <= today;
        return `<div class="cal-hour-bg-slot${pastSlot ? ' past' : ''}" data-ui-click="[&quot;openCalEventModal&quot;,&quot;${isoDay}&quot;,${h}]"></div>`;
      }).join('');
      const laidOut = layoutDayEvents(visible, d);
      const evBlocks = laidOut.map(it => {
        const e = it.event;
        const topPx = (it.startMin / 60) * HOUR_PX;
        const heightPx = Math.max(20, ((it.endMin - it.startMin) / 60) * HOUR_PX - 2);
        const widthPct = 100 / it.totalLanes;
        const leftPct = it.lane * widthPct;
        const st = new Date(e.start_ms), en = new Date(e.end_ms);
        const timeRange = `${pad2(st.getHours())}:${pad2(st.getMinutes())}–${pad2(en.getHours())}:${pad2(en.getMinutes())}`;
        const pastEv = e.end_ms <= today.getTime() ? ' past' : '';
        return `
          <div class="cal-week-event${pastEv}"
            data-ui-box="top:${topPx.toFixed(1)}px;height:${heightPx.toFixed(1)}px;left:calc(${leftPct}% + 2px);width:calc(${widthPct}% - 4px);background:${source(e).color}"
            title="${esc(label(e))} · ${esc(e.title)} (${timeRange})"
            data-ui-click="${detail(e)}" data-ui-stop="1">
            <div class="cal-week-event-time">${timeRange}</div>
            <div class="cal-week-event-title">${esc(e.title)}${online.length>1?` · ${esc(source(e).account.name)}`:''}</div>
          </div>`;
      }).join('');
      const nowLine = todayCol
        ? `<div class="cal-now-line" data-ui-top="${(((today.getHours() * 60) + today.getMinutes()) / 60 * HOUR_PX).toFixed(1)}px"></div>`
        : '';
      return `<div class="cal-day-col ${todayCol ? 'today-col' : ''} ${pastDay ? 'past-col' : ''}">${slots}${nowLine}${evBlocks}</div>`;
    }).join('');

    gridHtml = `
      <div class="cal-week-wrap">
        <div class="cal-week-header">
          <div class="cal-dow">Time</div>
          ${days.map(d => `<div class="cal-dow" ${isSameDay(d, today) ? 'data-ui-color="var(--accent-hi)"' : ''}>${dows[d.getDay()]} ${d.getMonth() + 1}/${d.getDate()}</div>`).join('')}
        </div>
        <div class="cal-week-scroll" id="calWeekScroll">
          <div class="cal-week-body">
            <div class="cal-hours-col">${hoursTicks}</div>
            ${dayColumnsHtml}
          </div>
        </div>
      </div>`;
  }

  el.innerHTML = `
    <div class="card">
      <div class="cal-toolbar">
        <div class="row">
          <button class="sm" data-ui-click="[&quot;shiftCal&quot;,-1]">‹ Prev</button>
          <button class="sm" data-ui-click="[&quot;uiCalToday&quot;]">Today</button>
          <button class="sm" data-ui-click="[&quot;shiftCal&quot;,1]">Next ›</button>
          <b class="u-e07e818b">${esc(titleLabel)}</b>
        </div>
        <div class="row">
          <button class="sm ${state.calView === 'month' ? 'primary' : ''}" data-ui-click="[&quot;uiCalView&quot;,&quot;month&quot;]">Month</button>
          <button class="sm ${state.calView === 'week' ? 'primary' : ''}" data-ui-click="[&quot;uiCalView&quot;,&quot;week&quot;]">Week</button>
          <button class="sm ${state.calView === 'agenda' ? 'primary' : ''}" data-ui-click="[&quot;uiCalView&quot;,&quot;agenda&quot;]">Agenda</button>
          <button class="sm primary" data-ui-click="[&quot;openCalEventModal&quot;]">+ New Event</button>
        </div>
      </div>
      <div class="calendar-filters">${calendarFilters(sources)}</div>
      ${view.missingCalendars?.length ? `<p class="warn-text">Unavailable: ${esc(view.missingCalendars.join(', '))}</p>` : ''}
    </div>
    ${gridHtml}`;

  const scroller = document.getElementById('calWeekScroll');
  if (scroller) scroller.scrollTop = scroll ?? 7 * HOUR_PX;
  scheduleCalendarShadeRefresh();
}

function scheduleCalendarShadeRefresh() {
  clearTimeout(window._calShadeTimer);
  if (state.tab !== 'calendar') return;
  window._calShadeTimer = setTimeout(() => {
    if (state.tab === 'calendar') redrawCalendar();
  }, 60_000);
}

function shiftCal(delta) {
  const d = new Date(state.calDate);
  if (state.calView !== 'week') d.setMonth(d.getMonth() + delta, 1);
  else d.setDate(d.getDate() + delta * 7);
  state.calDate = d;
  redrawCalendar();
}
function toggleCalSpace(sid, enabled) {
  if (enabled) state.disabledCalendars.delete(sid); else state.disabledCalendars.add(sid);
  redrawCalendar();
}
function openCalEventModal(isoDay = null, hour = 10, existing = null) {
  let startDate, endDate;
  if (existing) {
    startDate = new Date(existing.start_ms); endDate = new Date(existing.end_ms);
  } else if (isoDay) {
    const [y, m, d] = isoDay.split('-').map(Number);
    startDate = new Date(y, m - 1, d, hour, 0); endDate = new Date(y, m - 1, d, hour + 1, 0);
  } else {
    startDate = new Date(Date.now() + 3600000); endDate = new Date(Date.now() + 7200000);
  }
  const calOptions = calendarSources().filter(c=>existing ?
    c.key===calendarKey(existing.base,existing.space_id) : c.writable);
  if (!calOptions.length) return toast('Calendar unavailable',true);
  const active = calendarKey(accountBase,state.space);
  const visible = calOptions.filter(c=>!state.disabledCalendars.has(c.key));
  const defaultSpace = (visible.find(c=>c.key===active) || visible[0] || calOptions[0]).key;
  const readOnly = existing && !calOptions[0].writable;
  const local = !existing || existing.base===accountBase;
  openModal(`
    <h3>${readOnly ? 'Event details · Read only' : existing ? 'Edit Event' : 'New Calendar Event'}</h3>
    <input type="hidden" id="ceId" value="${esc(existing?.event_id || '')}" />
    <label class="field-label">Calendar</label>
    <select id="ceSpace" ${existing ? 'disabled' : ''}>
      ${calOptions.map(c => `<option data-base="${c.account.base}" value="${esc(c.key)}" ${c.key === defaultSpace ? 'selected' : ''}>${esc(c.account.name+' · '+c.name+' · '+c.account.server)}</option>`).join('')}
    </select>
    <label class="field-label">Title</label>
    <input id="ceTitle" value="${esc(existing?.title || '')}" placeholder="Weekly Sync" autofocus />
    <div class="split">
      <div><label class="field-label">Start</label><input id="ceStart" type="datetime-local" value="${toLocalDatetimeInput(startDate)}" /></div>
      <div><label class="field-label">End</label><input id="ceEnd" type="datetime-local" value="${toLocalDatetimeInput(endDate)}" /></div>
    </div>
    <div class="split">
      <div><label class="field-label">Location</label><input id="ceLoc" value="${esc(existing?.location || '')}" /></div>
      <div><label class="field-label">Repeat</label>
        <select id="ceRrule">
          <option value="" ${!existing?.rrule ? 'selected' : ''}>Does not repeat</option>
          <option value="FREQ=DAILY" ${existing?.rrule === 'FREQ=DAILY' ? 'selected' : ''}>Daily</option>
          <option value="FREQ=WEEKLY" ${existing?.rrule === 'FREQ=WEEKLY' ? 'selected' : ''}>Weekly</option>
          <option value="FREQ=MONTHLY" ${existing?.rrule === 'FREQ=MONTHLY' ? 'selected' : ''}>Monthly</option>
        </select>
      </div>
    </div>
    <label class="field-label">Remind me</label>${reminderSelectHtml('ceRemind', existing ? existing.reminder_minutes : 30)}
    <label class="field-label">Description</label><textarea id="ceDesc" rows="3">${esc(existing?.description || '')}</textarea>
    ${local && existing?.description ? `<div class="msg-item u-90ef6d2b"><span class="muted">Links:</span> ${renderMarkdown(existing.description, '')}</div>` : ''}
    ${existing?.rsvps?.length ? `<div class="u-mt-8"><span class="muted u-fs-12">RSVPs:</span> ${existing.rsvps.map(([u, st]) => `<span class="pill ${st === 'accepted' ? 'ok' : (st === 'declined' ? 'danger' : 'warn')}">${esc(local ? resolveName(u) : u)}: ${esc(st)}</span>`).join(' ')}</div>` : ''}
    <div class="row u-mt-14">
      ${readOnly?'':'<button class="primary" data-ui-click="[&quot;submitCalEvent&quot;]">Save Event</button>'}
      ${existing && !readOnly ? '<button class="danger" id="deleteEvent">Delete</button>' : ''}
      <button data-ui-click="[&quot;closeModal&quot;]">${readOnly?'Close':'Cancel'}</button>
    </div>`);
  if (readOnly) document.querySelectorAll('#modalBody input, #modalBody select, #modalBody textarea').forEach(el=>el.disabled=true);
  const remove = document.getElementById('deleteEvent');
  if (remove) remove.onclick = () => openConfirmModal('Delete Event',
    'Delete '+existing.title+' from '+accountLabel(calOptions[0].account)+'?', 'Delete Event',
    ()=>deleteCalEvent(calOptions[0].key,existing.event_id));
}
function openCalEventDetail(key) {
  const e = window._calEventsMap?.get(key);
  if (e) openCalEventModal(null, 10, e);
}
async function submitCalEvent() {
  const title = document.getElementById('ceTitle').value.trim();
  if (!title) return;
  const event_id = document.getElementById('ceId').value || null;
  const source = calendarSources().find(c=>c.key===document.getElementById('ceSpace').value && c.writable);
  if (!source) return toast('Calendar is no longer writable',true);
  const space = source.space;
  try {
    await api(`/api/spaces/${encodeURIComponent(space)}/calendar`, {
      method: 'POST',
      body: JSON.stringify({
        event_id, title,
        start_ms: new Date(document.getElementById('ceStart').value).getTime(),
        end_ms: new Date(document.getElementById('ceEnd').value).getTime(),
        timezone: Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC',
        rrule: document.getElementById('ceRrule')?.value || null,
        reminder_minutes: Number(document.getElementById('ceRemind')?.value ?? 30),
        location: document.getElementById('ceLoc').value,
        description: document.getElementById('ceDesc').value,
      })
    },source.account.base);
    state.disabledCalendars.delete(source.key);
    closeModal(); render(); toast('Saved to '+source.account.name+' · '+source.name);
  } catch (e) { toast(e.message, true); }
}
async function deleteCalEvent(key, eventId) {
  const source = calendarSources().find(c=>c.key===key && c.writable);
  if (!source) return toast('Calendar is no longer writable',true);
  const spaceId = source.space;
  try {
    await api(`/api/spaces/${encodeURIComponent(spaceId)}/calendar/${encodeURIComponent(eventId)}`, { method: 'DELETE' },source.account.base);
    render(); toast('Calendar event deleted');
  } catch (e) { toast(e.message, true); }
}

// ============================================================================
// 4. FILES (FOCUSED SINGLE-FILE VIEW + FOLDER BROWSER + DOCS/SHEETS/DECKS)
// ============================================================================

function docKind(path) {
  const l = path.toLowerCase();
  if (l.endsWith('.sheet')) return 'sheet';
  if (l.endsWith('.deck')) return 'deck';
  if (l.endsWith('.rdoc')) return 'rdoc';
  if (l.endsWith('.md')) return 'md';
  if (l.endsWith('.pdf')) return 'pdf';
  if (/\.(png|jpe?g|webp|gif)$/.test(l)) return 'image';
  if (/\.(mp4|m4v|webm|ogv|mov)$/.test(l)) return 'video';
  if (/\.(txt|json|csv|rs|ts|tsx|js|css|html|toml|yaml|yml|sh|py|sql|log|xml)$/.test(l)) return 'text';
  return 'binary';
}

function fileMimeType(f) {
  return String(f?.mime_type || '');
}

function isKnownPlainTextFile(f, kind = docKind(f?.path || '')) {
  return kind === 'text' || fileMimeType(f).startsWith('text/');
}

function looksLikePlainTextBytes(bytes) {
  if (!bytes || !bytes.length) return true;
  const sampleLen = Math.min(bytes.length, 8192);
  let ctrl = 0;
  for (let i = 0; i < sampleLen; i++) {
    const b = bytes[i];
    if (b === 0) return false;
    if (b < 32 && b !== 9 && b !== 10 && b !== 13) ctrl++;
  }
  let decodeEnd = sampleLen;
  if (sampleLen < bytes.length) {
    while (decodeEnd > 0 && (bytes[decodeEnd - 1] & 0xc0) === 0x80) decodeEnd--;
    if (decodeEnd > 0 && bytes[decodeEnd - 1] >= 0xc0) decodeEnd--;
  }
  try {
    new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(0, decodeEnd || sampleLen));
  } catch (_) {
    return false;
  }
  return ctrl / sampleLen <= 0.05;
}

async function fetchSpaceFileBytes(path) {
  const res = await fetch(`${accountBase}/api/spaces/${encodeURIComponent(state.space)}/file_download?path=${encodeURIComponent(path)}`, { credentials: 'same-origin' });
  if (!res.ok) throw new Error(await res.text());
  return new Uint8Array(await res.arrayBuffer());
}

function decodePlainTextBytes(bytes) {
  return new TextDecoder('utf-8').decode(bytes);
}

function plainTextFileBodyHtml(f, textBody) {
  if (state.textFileEditing) {
    state.docSavePending = { space: state.space, path: f.path, kind: 'text', versionId: f.version_id, mimeType: f.mime_type };
    return `
        <div class="card">
          <div class="row u-flex-end u-mb-8">
            <button class="sm primary" data-ui-click="[&quot;savePlainTextFile&quot;,&quot;${esc(f.path)}&quot;,&quot;${esc(f.version_id)}&quot;,&quot;${esc(f.mime_type)}&quot;]">Save New Version</button>
            <button class="sm" data-ui-click="[&quot;uiCancelTextEdit&quot;]">Cancel</button>
          </div>
          <textarea id="plainTextEd" rows="20" data-ui-input="[&quot;markDocDirty&quot;]">${esc(textBody)}</textarea>
        </div>`;
  }
  return `
        <div class="card">
          <div class="row u-flex-end u-mb-8">
            <button class="sm primary" data-ui-click="[&quot;uiStartTextEdit&quot;]">Edit File</button>
          </div>
          <div class="code-view u-264ac676">${esc(textBody)}</div>
        </div>`;
}

function binaryFileBodyHtml(f) {
  return `
        <div class="card">
          <h4 class="u-mt-0">Encrypted Binary File</h4>
          <p class="muted">MIME type: <code>${esc(f.mime_type)}</code> · Size: <b>${f.total_size} bytes</b></p>
          <button class="primary" data-ui-click="[&quot;downloadCurrentFile&quot;]">Download Decrypted File</button>
        </div>`;
}

// RFC 4180 CSV parser & exporter (sheet formulas & evaluator live in /assets/sheet.js)
function parseCsv(text) {
  const rows = [];
  let row = [], cur = '', inQuotes = false;
  const s = String(text || '').replace(/\r\n/g, '\n').replace(/\r/g, '\n');
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (inQuotes) {
      if (ch === '"' && s[i + 1] === '"') { cur += '"'; i++; }
      else if (ch === '"') inQuotes = false;
      else cur += ch;
    } else {
      if (ch === '"') inQuotes = true;
      else if (ch === ',') { row.push(cur); cur = ''; }
      else if (ch === '\n') { row.push(cur); rows.push(row); row = []; cur = ''; }
      else cur += ch;
    }
  }
  if (cur.length > 0 || row.length > 0) { row.push(cur); rows.push(row); }
  while (rows.length && rows[rows.length - 1].length === 1 && rows[rows.length - 1][0] === '') rows.pop();
  const maxCols = Math.max(8, ...rows.map(r => r.length));
  const padded = rows.map(r => { const copy = r.slice(); while (copy.length < maxCols) copy.push(''); return copy; });
  while (padded.length < 16) padded.push(Array(maxCols).fill(''));
  return padded;
}

function exportSheetCsv(useValues) {
  if (!state.sheetData) return;
  const grid = state.sheetData;
  const csvLines = grid.map((row, r) => row.map((raw, c) => {
    const v = useValues ? evalSheetCellDisplay(r, c, grid, state.sheetMeta?.styles) : String(raw ?? '');
    return /[",\n\r]/.test(v) ? `"${v.replace(/"/g, '""')}"` : v;
  }).join(','));
  const blob = new Blob([csvLines.join('\n')], { type: 'text/csv;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  const baseName = (state.activeFile?.path || 'sheet').split('/').pop().replace(/\.sheet$/i, '');
  a.href = url;
  a.download = `${baseName}${useValues ? '' : '-formulas'}.csv`;
  a.click();
  URL.revokeObjectURL(url);
}

function importCsvIntoSheet(inputEl) {
  const f = inputEl.files[0];
  if (!f) return;
  const reader = new FileReader();
  reader.onload = async () => {
    pushSheetUndo();
    state.sheetData = parseCsv(String(reader.result || ''));
    await saveLiveDocText(serializeSheetPayload());
    render();
    toast(`Imported ${f.name} into spreadsheet`);
  };
  reader.readAsText(f);
}

let editRevision = 0;
let liveSave = null;
// Per page, so another tab using the same client still sees external edits.
const editorOrigin = Array.from(crypto.getRandomValues(new Uint8Array(16)),
  byte => byte.toString(16).padStart(2,'0')).join('');

function writeLiveDoc(space, path, content) {
  const revision = editRevision;
  const write = (liveSave || Promise.resolve()).catch(() => {}).then(() =>
    api(`/api/spaces/${encodeURIComponent(space)}/live_doc/save`, {
      method: 'POST', headers: {'Content-Type':'application/json','X-Encollab-Editor':editorOrigin},
      body: JSON.stringify({ path, content })
    }));
  liveSave = write;
  return write.then(() => {
    if (state.space !== space || state.activeFile?.path !== path) return;
    const bytes = new TextEncoder().encode(content).length;
    state.activeFile.total_size = bytes;
    const label = document.getElementById('activeFileSize');
    if (label) label.textContent = bytes + ' B';
    if (editRevision === revision && liveSave === write) clearDocDirty();
  }).finally(() => { if (liveSave === write) liveSave = null; });
}

async function downloadCurrentFile() {
  const space = state.space, path = state.activeFile?.path;
  if (!path) return;
  try {
    if (liveSave) await liveSave;
    if (state.space !== space || state.activeFile?.path !== path) return;
    if ((state.docDirty || state.docSavePending) && !(await flushPendingDocSave())) return;
    if (!state.docDirty && state.space === space && state.activeFile?.path === path) {
      await downloadSpaceFile(space, path);
    }
  } catch (err) { toast(err.message, true); }
}

const DOC_AUTOSAVE_MS = 5000;

function scheduleDocAutosave() {
  if (window._docAutoSaveTimer) return;
  window._docAutoSaveTimer = setTimeout(() => {
    window._docAutoSaveTimer = null;
    if (state.docDirty && state.docSavePending && state.tab === 'files' && state.activeFile) {
      Promise.resolve(performPendingDocSave(true)).catch(() => {}).finally(() => {
        if (state.docDirty) scheduleDocAutosave();
      });
    }
  }, DOC_AUTOSAVE_MS);
}

function markDocDirty() {
  editRevision++;
  state.docDirty = true;
  const b = document.getElementById('docDirtyBadge');
  if (b) { b.textContent = 'Unsaved'; b.className = 'pill warn'; }
  scheduleDocAutosave();
  noteLocalDocActivity();
}

function clearDocDirty() {
  state.docDirty = false;
  clearTimeout(window._docAutoSaveTimer);
  window._docAutoSaveTimer = null;
  const b = document.getElementById('docDirtyBadge');
  if (b) { b.textContent = 'Saved'; b.className = 'pill ok'; }
}

function getActiveDocContentForSave(pend) {
  if (!pend) return null;
  if (pend.kind === 'md') {
    const ed = document.getElementById('liveMdEditor');
    return ed ? ed.value : null;
  }
  if (pend.kind === 'rdoc') {
    const ed = document.getElementById('richEd');
    return ed ? sanitizeRichHtml(ed.innerHTML) : null;
  }
  if (pend.kind === 'sheet') {
    const focused = document.activeElement;
    if (focused && (focused.classList?.contains('sheet-cell-input') || focused.id === 'sheetFormulaBar')) {
      focused.dispatchEvent(new Event('change', { bubbles: true }));
    }
    return state.sheetData ? serializeSheetPayload() : null;
  }
  if (pend.kind === 'deck') {
    return state.deckData ? JSON.stringify(state.deckData) : null;
  }
  if (pend.kind === 'text') {
    const ed = document.getElementById('plainTextEd');
    return ed ? ed.value : null;
  }
  return null;
}

async function performPendingDocSave(silent = false) {
  const pend = state.docSavePending;
  if (!state.docDirty || !pend) return true;
  const content = getActiveDocContentForSave(pend);
  if (content === null) {
    state.docDirty = false;
    return true;
  }
  if (pend.kind === 'text') {
    await uploadBytesToPathInSpace(pend.space, pend.path, pend.mimeType || 'text/plain', new TextEncoder().encode(content), pend.versionId);
  } else {
    await writeLiveDoc(pend.space, pend.path, content);
  }
  if (pend.kind === 'text') clearDocDirty();
  if (!silent) toast(`Saved ${pend.path}`);
  return true;
}

function flushPendingDocSave() {
  clearTimeout(window._docAutoSaveTimer);
  window._docAutoSaveTimer = null;
  const pend = state.docSavePending;
  if (!state.docDirty || !pend) return Promise.resolve(true);

  return new Promise((resolve) => {
    const attempt = async () => {
      openModal(`
        <h3>Saving...</h3>
        <p class="muted u-c1fafc23">Encrypting &amp; syncing changes to <code class="mono">${esc(pend.path)}</code>...</p>`);
      try {
        await performPendingDocSave(true);
        closeModal();
        toast(`Saved ${pend.path}`);
        resolve(true);
      } catch (err) {
        openModal(`
          <h3 class="u-5de693e6">Save Failed</h3>
          <div class="alert-banner">${esc(err?.message || String(err))}</div>
          <p class="muted">Your edits to <code class="mono">${esc(pend.path)}</code> have not been synced yet.</p>
          <div class="row-wrap u-56f43562">
            <button class="primary" id="saveRetryBtn">Retry Save</button>
            <button id="saveStayBtn">Stay &amp; Keep Editing</button>
            <button class="danger" id="saveDiscardBtn">Discard Changes</button>
          </div>`);
        document.getElementById('saveRetryBtn').onclick = () => attempt();
        document.getElementById('saveStayBtn').onclick = () => { closeModal(); resolve(false); };
        document.getElementById('saveDiscardBtn').onclick = () => { clearDocDirty(); closeModal(); resolve(true); };
      }
    };
    attempt();
  });
}

window.addEventListener('beforeunload', (e) => {
  if (state.docDirty) {
    e.preventDefault();
    e.returnValue = '';
  }
});

async function backToFiles() {
  if (!(await flushPendingDocSave())) return;
  stopDocPresence();
  state.activeFile = null;
  state.docSavePending = null;
  state.docDirty = false;
  state.sheetMeta = null;
  state.textFileEditing = false;
  render();
}

async function toggleMdViewMode(nextMode) {
  if (state.mdViewMode === 'edit' && nextMode === 'read') {
    if (!(await flushPendingDocSave())) return;
  }
  state.mdViewMode = nextMode;
  render();
}

let sheetLoader;
function loadSheetEditor() {
  return sheetLoader ??= new Promise((resolve,reject)=>{
    const script = document.createElement('script');
    script.src = 'assets/sheet.js';
    script.onload = resolve;
    script.onerror = ()=>{ sheetLoader = null; reject(Error('Could not load spreadsheet editor')); };
    document.head.append(script);
  });
}
async function renderFiles(el, snapshot, pushedDoc) {
  const files = currentView.files = snapshot ?? await api(`/api/spaces/${encodeURIComponent(state.space)}/files`);

  // FOCUSED SINGLE-FILE MODE: render ONLY the selected file
  if (state.activeFile) {
    const f = files.find(x => x.path === state.activeFile.path) || state.activeFile;
    state.activeFile = f;
    const kind = docKind(f.path);
    const mime = fileMimeType(f);
    const spacePrefix = state.space === state.me.user_id ? 'me' : state.space;
    const universalHref = `#/${spacePrefix}/folder/${encodeURIComponent(f.path)}`;

    let bodyHtml = '';
    let displayKind = kind;
    let plainTextPreview = false;
    state.docSavePending = null;
    if (kind === 'md') {
      const docData = pushedDoc ?? await api(`/api/spaces/${encodeURIComponent(state.space)}/live_doc?path=${encodeURIComponent(f.path)}`);
      if (state.mdViewMode === 'edit') {
        state.docSavePending = { space: state.space, path: f.path, kind: 'md' };
        bodyHtml = `
          <div class="card">
            <div class="row-wrap u-row-between u-mb-8">
              <span class="muted u-fs-12">Relative images like <code>![alt](diagram.png)</code> resolve in <code>${esc(dirOf(f.path) || '/')}</code></span>
              <div class="row">
                <label class="u-pointer">
                  <input type="file" accept="image/png,image/jpeg,image/webp,image/gif" data-ui-change="[&quot;uploadImageIntoMd&quot;,&quot;$el&quot;]" class="hidden" />
                  <span class="u-97da490d">📎 Insert Image</span>
                </label>
                <button class="sm" data-ui-click="[&quot;toggleMdViewMode&quot;,&quot;read&quot;]">👁 Read View</button>
                <button class="sm primary" data-ui-click="[&quot;uiSaveMd&quot;]">Save</button>
              </div>
            </div>
            <div class="split">
              <div class="doc-editor-wrap">
                <textarea id="liveMdEditor" rows="18" data-ui-input="[&quot;uiPreviewMd&quot;,&quot;$value&quot;,&quot;${esc(f.path)}&quot;]">${esc(docData.content)}</textarea>
              </div>
              <div id="liveMdPreview" class="md-preview">${renderMarkdown(docData.content, f.path)}</div>
            </div>
          </div>`;
      } else {
        bodyHtml = `
          <div class="card">
            <div class="row u-flex-end u-mb-8">
              <button class="sm primary" data-ui-click="[&quot;toggleMdViewMode&quot;,&quot;edit&quot;]">✎ Edit</button>
            </div>
            <div id="liveMdPreview" class="md-preview u-7382dcfc">${renderMarkdown(docData.content, f.path)}</div>
          </div>`;
      }
    } else if (kind === 'rdoc') {
      const docData = pushedDoc ?? await api(`/api/spaces/${encodeURIComponent(state.space)}/live_doc?path=${encodeURIComponent(f.path)}`);
      state.docSavePending = { space: state.space, path: f.path, kind: 'rdoc' };
      bodyHtml = `
        <div class="card">
          <div class="row u-flex-end u-mb-8">
            <button class="sm primary" data-ui-click="[&quot;uiSaveRich&quot;]">Save</button>
          </div>
          <div class="editor-toolbar">
            <button class="sm" data-ui-click="[&quot;uiRich&quot;,&quot;bold&quot;]"><b>B</b></button>
            <button class="sm" data-ui-click="[&quot;uiRich&quot;,&quot;italic&quot;]"><i>I</i></button>
            <button class="sm" data-ui-click="[&quot;uiRich&quot;,&quot;underline&quot;]"><u>U</u></button>
            <button class="sm" data-ui-click="[&quot;uiRich&quot;,&quot;formatBlock&quot;,&quot;h2&quot;]">H2</button>
            <button class="sm" data-ui-click="[&quot;uiRich&quot;,&quot;formatBlock&quot;,&quot;p&quot;]">P</button>
            <button class="sm" data-ui-click="[&quot;uiRich&quot;,&quot;insertUnorderedList&quot;]">• List</button>
            <button class="sm" data-ui-click="[&quot;uiRich&quot;,&quot;insertOrderedList&quot;]">1. List</button>
            <button class="sm" data-ui-click="[&quot;uiRich&quot;,&quot;formatBlock&quot;,&quot;blockquote&quot;]">Quote</button>
          </div>
          <div class="doc-editor-wrap">
            <div id="richEd" class="rich-editor" contenteditable="true" data-ui-input="[&quot;markDocDirty&quot;]">${sanitizeRichHtml(docData.content)}</div>
          </div>
        </div>`;
    } else if (kind === 'sheet') {
      await loadSheetEditor();
      if (state.activeFile !== f || state.tab !== 'files') return;
      const docData = pushedDoc ?? await api(`/api/spaces/${encodeURIComponent(state.space)}/live_doc?path=${encodeURIComponent(f.path)}`);
      state.docSavePending = { space: state.space, path: f.path, kind: 'sheet' };
      bodyHtml = renderSheetEditorHtml(f.path, docData.content, !!pushedDoc);
    } else if (kind === 'deck') {
      const docData = pushedDoc ?? await api(`/api/spaces/${encodeURIComponent(state.space)}/live_doc?path=${encodeURIComponent(f.path)}`);
      state.docSavePending = { space: state.space, path: f.path, kind: 'deck' };
      let slides;
      try { slides = JSON.parse(docData.content); } catch (_) { slides = [{ title: 'Title Slide', body: '' }]; }
      if (!Array.isArray(slides) || !slides.length) slides = [{ title: 'Slide 1', body: '' }];
      state.deckData = slides;
      if (state.activeSlideIdx >= slides.length) state.activeSlideIdx = 0;
      const curSlide = slides[state.activeSlideIdx];
      bodyHtml = `
        <div class="card">
          <div class="row u-314d1efc">
            <button class="sm" data-ui-click="[&quot;addSlide&quot;]">+ Slide</button>
            <button class="sm primary" data-ui-click="[&quot;openPresenter&quot;]">▶ Present</button>
            <button class="sm primary" data-ui-click="[&quot;uiSaveDeck&quot;]">Save</button>
          </div>
          <div class="deck-layout">
            <div>
              ${slides.map((s, idx) => `<div class="slide-thumb ${idx === state.activeSlideIdx ? 'active' : ''}" data-ui-click="[&quot;uiSelectSlide&quot;,${idx}]"><b>${idx + 1}. ${esc(s.title || 'Untitled')}</b></div>`).join('')}
            </div>
            <div>
              <div class="slide-stage" id="slideStage">
                <h1 class="u-249d0105">${esc(curSlide.title)}</h1>
                <div class="u-fs-16">${renderMarkdown(curSlide.body, f.path)}</div>
              </div>
              <input id="slTitle" value="${esc(curSlide.title)}" placeholder="Slide title"
                data-ui-input="[&quot;uiDeckTitle&quot;,&quot;$value&quot;]" class="u-mt-10" />
              <textarea id="slBody" rows="4" placeholder="Slide Markdown bullets..."
                data-ui-input="[&quot;uiDeckBody&quot;,&quot;$value&quot;]" class="u-mt-6">${esc(curSlide.body)}</textarea>
            </div>
          </div>
        </div>`;
    } else if (kind === 'image' || mime.startsWith('image/')) {
      const imgSrc = `${accountBase}/api/spaces/${encodeURIComponent(state.space)}/file_raw?path=${encodeURIComponent(f.path)}`;
      bodyHtml = `<div class="focused-image-stage"><img src="${imgSrc}" alt="${esc(f.path)}" /></div>`;
    } else if (kind === 'video' || mime.startsWith('video/')) {
      const videoSrc = `${accountBase}/api/spaces/${encodeURIComponent(state.space)}/file_raw?path=${encodeURIComponent(f.path)}`;
      bodyHtml = `<div class="focused-image-stage"><video src="${videoSrc}" controls playsinline preload="metadata" title="${esc(f.path)}"></video></div>`;
    } else if (kind === 'pdf' || mime === 'application/pdf') {
      const pdfSrc = `${accountBase}/api/spaces/${encodeURIComponent(state.space)}/file_raw?path=${encodeURIComponent(f.path)}`;
      bodyHtml = `
        <div class="card u-e2c960fb">
          <iframe src="${pdfSrc}" title="${esc(f.path)}" class="u-pdf-frame"></iframe>
        </div>`;
    } else if (isKnownPlainTextFile(f, kind)) {
      const txtRes = await fetch(`${accountBase}/api/spaces/${encodeURIComponent(state.space)}/file_download?path=${encodeURIComponent(f.path)}`, { credentials: 'same-origin' });
      const textBody = txtRes.ok ? await txtRes.text() : 'Failed to load file contents.';
      if (state.tab !== 'files' || state.activeFile?.path !== f.path) return;
      plainTextPreview = true;
      bodyHtml = plainTextFileBodyHtml(f, textBody);
    } else {
      try {
        const bytes = await fetchSpaceFileBytes(f.path);
        if (state.tab !== 'files' || state.activeFile?.path !== f.path) return;
        if (looksLikePlainTextBytes(bytes)) {
          plainTextPreview = true;
          displayKind = 'text';
          bodyHtml = plainTextFileBodyHtml(f, decodePlainTextBytes(bytes));
        } else {
          bodyHtml = binaryFileBodyHtml(f);
        }
      } catch (_) {
        if (state.tab !== 'files' || state.activeFile?.path !== f.path) return;
        bodyHtml = binaryFileBodyHtml(f);
      }
    }

    const topBar = `
      <div class="card file-topbar">
        <div class="row">
          <button class="sm" data-ui-click="[&quot;backToFiles&quot;]">← Back to Files</button>
          <span class="mono"><b>${esc(f.path)}</b></span>
          <span class="pill ok">${displayKind.toUpperCase()}</span>
          ${(kind === 'sheet' || kind === 'rdoc' || kind === 'deck' || (kind === 'md' && state.mdViewMode === 'edit') || (plainTextPreview && state.textFileEditing))
            ? `<span id="docDirtyBadge" class="pill ${state.docDirty ? 'warn' : 'ok'}">${state.docDirty ? 'Unsaved' : 'Saved'}</span>`
            : ''}
          <span id="activeFileSize" class="mono muted">${f.total_size} B</span>
        </div>
        <div id="docPresenceBar" class="doc-presence-bar" hidden></div>
        <div class="row-wrap">
          <button class="sm" data-ui-click="[&quot;uiCopy&quot;,&quot;${esc(universalHref)}&quot;,&quot;Copied link&quot;]">Copy Link</button>
          <button class="sm" data-ui-click="[&quot;openRenameFileModal&quot;,&quot;${esc(f.path)}&quot;]">Move / Rename</button>
          <button class="sm" data-ui-click="[&quot;downloadCurrentFile&quot;]">Download</button>
          <button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Delete File&quot;,&quot;Delete ${esc(f.path)}?&quot;,&quot;Delete File&quot;,&quot;deleteFile&quot;,&quot;${esc(f.path)}&quot;]">Delete</button>
        </div>
      </div>`;

    el.innerHTML = topBar + bodyHtml;
    if (kind === 'sheet') attachSheetHandlers();
    if (['md', 'rdoc', 'sheet', 'deck'].includes(kind)) startDocPresence(f.path);
    else stopDocPresence();
    return;
  }
  stopDocPresence();
  state.docSavePending = null;
  state.docDirty = false;

  // FOLDER BROWSER MODE
  const prefix = state.activeFolder ? state.activeFolder + '/' : '';
  const subfolders = new Set();
  const folderFiles = [];
  for (const f of files) {
    if (!f.path.startsWith(prefix)) continue;
    const rest = f.path.slice(prefix.length);
    const slash = rest.indexOf('/');
    if (slash >= 0) subfolders.add(rest.slice(0, slash));
    else folderFiles.push(f);
  }
  const crumbs = state.activeFolder ? state.activeFolder.split('/') : [];

  el.innerHTML = `
    <div class="files-browser"
      data-ui-dragover="[&quot;uiFileDropOver&quot;]"
      data-ui-dragleave="[&quot;uiFileDropLeave&quot;]"
      data-ui-drop="[&quot;uiFileDropUpload&quot;,&quot;$event&quot;]">
    <div class="card row-wrap u-row-between">
      <div class="breadcrumbs">
        <span class="crumb" data-ui-click="[&quot;uiOpenFolder&quot;,&quot;&quot;]"><b>Root</b></span>
        ${crumbs.map((c, idx) => {
          const pathTo = crumbs.slice(0, idx + 1).join('/');
          return `/ <span class="crumb" data-ui-click="[&quot;uiOpenFolder&quot;,&quot;${esc(pathTo)}&quot;]">${esc(c)}</span>`;
        }).join(' ')}
      </div>
      <div class="row-wrap">
        <button class="primary" data-ui-click="[&quot;openNewDocModal&quot;]">+ New Document</button>
        <button data-ui-click="[&quot;openUploadFileModal&quot;]">↑ Upload File</button>
      </div>
    </div>
    ${Array.from(subfolders).sort().map(dir => {
      const next = prefix + dir;
      return `<div class="file-row" data-ui-click="[&quot;uiOpenFolder&quot;,&quot;${esc(next)}&quot;]">
        <div>📁 <b>${esc(dir)}/</b></div>
        <span class="muted">Folder</span>
      </div>`;
    }).join('')}
    ${folderFiles.map(f => {
      const k = docKind(f.path);
      const shortName = f.path.slice(prefix.length);
      return `
      <div class="file-row" data-ui-click="[&quot;openFileEntry&quot;,&quot;${esc(f.path)}&quot;]">
        <div class="row">
          <span>${k === 'image' ? '🖼️' : k === 'video' ? '🎬' : k === 'pdf' ? '📕' : k === 'sheet' ? '📊' : k === 'deck' ? '📽️' : k === 'md' || k === 'rdoc' ? '📝' : '📄'}</span>
          <b>${esc(shortName)}</b>
          ${f.is_live_doc ? `<span class="pill ok">${k.toUpperCase()}</span>` : ''}
          <span class="mono muted">${f.total_size} B</span>
        </div>
        <div class="row" data-ui-click="[&quot;uiNoop&quot;]" data-ui-stop="1">
          <button class="sm" data-ui-click="[&quot;uiDownloadFile&quot;,&quot;${esc(f.path)}&quot;]">Download</button>
          <button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Delete File&quot;,&quot;Delete ${esc(f.path)}?&quot;,&quot;Delete File&quot;,&quot;deleteFile&quot;,&quot;${esc(f.path)}&quot;]">Delete</button>
        </div>
      </div>`;
    }).join('')}
    ${(!subfolders.size && !folderFiles.length) ? '<div class="card muted">This folder is empty. Create a collaborative doc or drop files here to upload.</div>' : ''}
    <div id="fileDropZone" class="drop-zone"
      data-ui-dragover="[&quot;uiDragOver&quot;,&quot;$el&quot;]"
      data-ui-dragleave="[&quot;uiDragLeave&quot;,&quot;$el&quot;]"
      data-ui-drop="[&quot;handleFileDropUpload&quot;,&quot;$event&quot;,&quot;$el&quot;]">
      Drop files here to encrypt and upload into <code>${esc(state.activeFolder || '/')}</code>
    </div>
    </div>`;
  window._currentSpaceFiles = files;
}

async function handleFileDropUpload(ev, zoneEl) {
  ev.preventDefault();
  ev.stopPropagation();
  zoneEl?.classList.remove('drag-over');
  const dropped = Array.from(ev.dataTransfer?.files || []);
  if (!dropped.length) return;
  try {
    for (const f of dropped) {
      const fullPath = state.activeFolder ? `${state.activeFolder}/${f.name}` : f.name;
      await uploadBytesToPath(fullPath, f.type || 'application/octet-stream', f, null);
    }
    render();
    toast(`Uploaded ${dropped.length} encrypted file(s)`);
  } catch (e) { toast(e.message, true); }
}

function openRenameFileModal(oldPath) {
  openModal(`
    <h3>Move / Rename File</h3>
    <label class="field-label">New Path</label>
    <input id="rfNewPath" value="${esc(oldPath)}" autofocus />
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitRenameFile&quot;,&quot;${esc(oldPath)}&quot;]">Move / Rename</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}
async function submitRenameFile(oldPath) {
  const newPath = document.getElementById('rfNewPath').value.trim().replace(/^\/+/, '');
  if (!newPath || newPath === oldPath) return closeModal();
  try {
    const f = state.activeFile;
    if (f?.is_live_doc) {
      const docData = await api(`/api/spaces/${encodeURIComponent(state.space)}/live_doc?path=${encodeURIComponent(oldPath)}`);
      await api(`/api/spaces/${encodeURIComponent(state.space)}/live_doc`, {
        method: 'POST', body: JSON.stringify({ path: newPath, content: docData.content })
      });
    } else {
      const res = await fetch(`${accountBase}/api/spaces/${encodeURIComponent(state.space)}/file_download?path=${encodeURIComponent(oldPath)}`, { credentials: 'same-origin' });
      const buf = await res.arrayBuffer();
      await uploadBytesToPath(newPath, f?.mime_type || 'application/octet-stream', buf, null);
    }
    await api(`/api/spaces/${encodeURIComponent(state.space)}/files?path=${encodeURIComponent(oldPath)}`, { method: 'DELETE' });
    closeModal();
    state.activeFolder = dirOf(newPath);
    state.activeFile = { ...(f || {}), path: newPath };
    state.sheetMeta = null;
    render();
    toast(`Moved to ${newPath}`);
  } catch (e) { toast(e.message, true); }
}

async function openFileEntry(path) {
  if (!(await flushPendingDocSave())) return;
  stopDocPresence();
  const found = (window._currentSpaceFiles || []).find(f => f.path === path);
  state.activeFile = found || { path, mime_type: 'application/octet-stream', total_size: 0, is_live_doc: false };
  state.mdViewMode = 'read';
  state.docDirty = false;
  state.docSavePending = null;
  state.sheetMeta = null;
  state.textFileEditing = false;
  state.activeSlideIdx = 0;
  render();
}

function openNewDocModal() {
  const folderPrefix = state.activeFolder ? state.activeFolder + '/' : '';
  openModal(`
    <h3>Create Collaborative Document</h3>
    <label class="field-label">Document Type</label>
    <select id="ndKind">
      <option value="md">Markdown Document (.md) — supports relative images</option>
      <option value="rdoc">Rich Document (.rdoc) — WYSIWYG formatting</option>
      <option value="sheet">Spreadsheet (.sheet) — formulas &amp; CSV</option>
      <option value="deck">Presentation Deck (.deck) — slides &amp; presenter</option>
    </select>
    <label class="field-label">Path (relative to workspace root)</label>
    <input id="ndPath" value="${esc(folderPrefix)}notes.md" autofocus />
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitNewDoc&quot;]">Create &amp; Open</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
  document.getElementById('ndKind').onchange = (e) => {
    const inp = document.getElementById('ndPath');
    const cur = inp.value.replace(/\.(md|rdoc|sheet|deck)$/i, '');
    inp.value = `${cur}.${e.target.value}`;
  };
}

async function submitNewDoc() {
  const kind = document.getElementById('ndKind').value;
  let path = document.getElementById('ndPath').value.trim().replace(/^\/+/, '');
  if (!path) return;
  if (!path.endsWith('.' + kind)) path += '.' + kind;
  const initMap = {
    md: `# ${path.split('/').pop()}\n\nWrite collaboratively here.\n`,
    rdoc: '<h2>Untitled Document</h2><p>Start writing rich formatted text here...</p>',
    sheet: JSON.stringify([['Item', 'Qty', 'Price', 'Total', '', '', '', ''], ['Servers', '2', '45', '=B2*C2', '', '', '', ''], ['Storage', '4', '12', '=B3*C3', '', '', '', ''], ['Grand Total', '', '', '=SUM(D2:D3)', '', '', '', ''], ...Array.from({ length: 11 }, () => Array(8).fill(''))]),
    deck: JSON.stringify([{ title: 'Project Kickoff', body: '**End-to-End Encrypted** presentation\n- Collaborative encrypted slides' }, { title: 'Next Steps', body: '1. Review milestones\n2. Ship' }]),
  };
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/live_doc`, {
      method: 'POST', body: JSON.stringify({ path, content: initMap[kind] })
    });
    closeModal();
    state.activeFolder = dirOf(path);
    state.activeFile = { path, mime_type: 'text/markdown', total_size: initMap[kind].length, is_live_doc: true };
    state.mdViewMode = kind === 'md' ? 'edit' : 'read';
    state.docDirty = false;
    state.sheetMeta = null;
    state.activeSlideIdx = 0;
    render();
  } catch (e) { toast(e.message, true); }
}

function openUploadFileModal() {
  openModal(`
    <h3>Upload Encrypted File</h3>
    <label class="field-label">Destination Folder (optional, e.g. docs/images)</label>
    <input id="ufFolder" value="${esc(state.activeFolder)}" placeholder="(root)" />
    <label class="field-label">Select File</label>
    <input type="file" id="ufFile" />
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitUploadFile&quot;]">Encrypt &amp; Upload</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}

async function submitUploadFile() {
  const f = document.getElementById('ufFile').files[0];
  if (!f) return toast('Choose a file first', true);
  const folder = document.getElementById('ufFolder').value.trim().replace(/^\/+|\/+$/g, '');
  const fullPath = folder ? `${folder}/${f.name}` : f.name;
  try {
    await uploadBytesToPath(fullPath, f.type || 'application/octet-stream', f, null);
    closeModal();
    state.activeFolder = folder;
    render();
    toast(`Uploaded ${fullPath}`);
  } catch (e) { toast(e.message, true); }
}

async function uploadBytesToPathInSpace(spaceId, path, mimeType, body, parentVer) {
  const total = body?.size ?? body?.byteLength ?? body?.length ?? 0;
  const name = String(path || '').split('/').pop() || 'file';
  const transfer = beginTransfer(`Uploading ${name}`, total);
  try {
    const result = await new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      xhr.open('PUT', `${accountBase}/api/spaces/${encodeURIComponent(spaceId)}/files`);
      xhr.withCredentials = true;
      xhr.setRequestHeader('Content-Type', mimeType || 'application/octet-stream');
      xhr.setRequestHeader('X-Encollab-Path', encodeURIComponent(path));
      if (parentVer) {
        xhr.setRequestHeader('X-Encollab-Parent-Version', parentVer);
        xhr.setRequestHeader('X-Encollab-Editor', editorOrigin);
      }
      xhr.upload.onprogress = (ev) => {
        if (ev.lengthComputable) transfer.update(ev.loaded, ev.total);
        else transfer.update(ev.loaded, total);
      };
      xhr.upload.onload = () => {
        transfer.update(total || 1, total || 1);
        transfer.setLabel(`Finishing encrypted upload of ${name}`);
      };
      xhr.onload = () => {
        if (xhr.status < 200 || xhr.status >= 300) {
          reject(new Error(xhr.responseText || `Upload failed (${xhr.status})`));
          return;
        }
        const ct = xhr.getResponseHeader('content-type') || '';
        if (ct.includes('application/json')) {
          try { resolve(JSON.parse(xhr.responseText)); }
          catch (err) { reject(err); }
        } else {
          resolve(xhr.responseText);
        }
      };
      xhr.onerror = () => reject(new Error('Upload failed'));
      xhr.onabort = () => reject(new Error('Upload cancelled'));
      xhr.send(body);
    });
    return result;
  } finally {
    transfer.end();
  }
}

async function uploadBytesToPath(path, mimeType, body, parentVer) {
  return uploadBytesToPathInSpace(state.space, path, mimeType, body, parentVer);
}

async function uploadImageIntoMd(inputEl) {
  const f = inputEl.files[0];
  if (!f || !state.activeFile) return;
  const folder = dirOf(state.activeFile.path);
  const fullPath = folder ? `${folder}/${f.name}` : f.name;
  try {
    await uploadBytesToPath(fullPath, f.type || 'image/png', f, null);
    const ed = document.getElementById('liveMdEditor');
    const snippet = `\n![${f.name}](${f.name})\n`;
    const pos = ed.selectionStart ?? ed.value.length;
    ed.value = ed.value.slice(0, pos) + snippet + ed.value.slice(pos);
    markDocDirty();
    document.getElementById('liveMdPreview').innerHTML = renderMarkdown(ed.value, state.activeFile.path);
    toast(`Uploaded ${fullPath} & inserted image`);
  } catch (e) { toast(e.message, true); }
}

async function savePlainTextFile(path, parentVer, mimeType) {
  const text = document.getElementById('plainTextEd').value;
  try {
    const version = state.activeFile?.path === path ? state.activeFile.version_id : parentVer;
    await uploadBytesToPath(path, mimeType || 'text/plain', new TextEncoder().encode(text), version);
    clearDocDirty();
    state.textFileEditing = false;
    render();
    toast('Saved new encrypted version');
  } catch (e) { toast(e.message, true); }
}

const DOC_PRESENCE_TTL_MS = 30000;
const DOC_PRESENCE_SEND_MS = 250;
const remoteDocCursors = new Map();
const docPresence = { space: null, path: null, lastSent: 0, lastLocalAt: 0, sendTimer: null };

function isTeamSpace(space) {
  return typeof space === 'string' && space.startsWith('t1');
}

function presenceDisplayName(uid) {
  const member = (state.spaceMembers || []).find(x => x.user_id === uid);
  if (member?.display_name) return member.display_name;
  return resolveName(uid);
}

function presenceColor(uid) {
  return spaceColor(uid || '');
}

function richCaretOffset(root) {
  const sel = window.getSelection();
  if (!root || !sel || !sel.rangeCount) return 0;
  const range = sel.getRangeAt(0);
  if (!root.contains(range.startContainer)) return 0;
  const pre = range.cloneRange();
  pre.selectNodeContents(root);
  pre.setEnd(range.startContainer, range.startOffset);
  return pre.toString().length;
}

function captureLocalDocCursor() {
  const path = state.activeFile?.path;
  if (!path) return null;
  const kind = docKind(path);
  if (kind === 'md') {
    const ed = document.getElementById('liveMdEditor');
    if (ed) return { kind, field: 'editor', offset: ed.selectionStart ?? 0, end: ed.selectionEnd ?? 0 };
    return { kind, field: 'preview', offset: 0, end: 0 };
  }
  if (kind === 'rdoc') {
    const ed = document.getElementById('richEd');
    const offset = richCaretOffset(ed);
    return { kind, field: 'editor', offset, end: offset };
  }
  if (kind === 'sheet') {
    const active = document.activeElement;
    if (active?.classList?.contains('sheet-cell-input')) {
      return {
        kind,
        row: Number(active.dataset.r) || 0,
        col: Number(active.dataset.c) || 0,
        offset: active.selectionStart ?? 0,
      };
    }
    const sel = state.sheetMeta?.selection;
    return { kind, row: sel?.r1 ?? 0, col: sel?.c1 ?? 0 };
  }
  if (kind === 'deck') {
    const body = document.getElementById('slBody');
    const title = document.getElementById('slTitle');
    const field = document.activeElement === body ? 'body' : 'title';
    const el = field === 'body' ? body : title;
    return { kind, slide: state.activeSlideIdx || 0, field, offset: el?.selectionStart ?? 0, end: el?.selectionEnd ?? 0 };
  }
  return null;
}

function describeDocCursor(cursor) {
  if (!cursor) return 'in this doc';
  if (cursor.kind === 'sheet') {
    const label = typeof cellCoord === 'function' ? cellCoord(cursor.row || 0, cursor.col || 0) : `R${(cursor.row || 0) + 1}C${(cursor.col || 0) + 1}`;
    return `cell ${label}`;
  }
  if (cursor.kind === 'deck') {
    return `slide ${(cursor.slide || 0) + 1}${cursor.field ? ' · ' + cursor.field : ''}`;
  }
  const offset = cursor.offset || 0;
  const text = cursor.kind === 'md'
    ? (document.getElementById('liveMdEditor')?.value || '')
    : (document.getElementById('richEd')?.innerText || '');
  const before = text.slice(0, offset);
  const line = before.split('\n').length;
  const col = before.length - before.lastIndexOf('\n');
  return `line ${line}, col ${col}`;
}

function textareaCaretPoint(ta, offset) {
  const style = getComputedStyle(ta);
  const mirror = document.createElement('div');
  const props = ['boxSizing', 'width', 'fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'letterSpacing', 'lineHeight', 'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft', 'borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth', 'whiteSpace', 'wordWrap', 'overflowWrap', 'tabSize'];
  mirror.style.position = 'absolute';
  mirror.style.visibility = 'hidden';
  mirror.style.whiteSpace = 'pre-wrap';
  mirror.style.wordWrap = 'break-word';
  mirror.style.overflow = 'hidden';
  for (const prop of props) mirror.style[prop] = style[prop];
  mirror.style.width = `${ta.clientWidth}px`;
  const safe = Math.max(0, Math.min(offset || 0, ta.value.length));
  mirror.textContent = ta.value.slice(0, safe);
  const marker = document.createElement('span');
  marker.textContent = '\u200b';
  mirror.appendChild(marker);
  document.body.appendChild(mirror);
  const point = { top: marker.offsetTop - ta.scrollTop, left: marker.offsetLeft - ta.scrollLeft };
  mirror.remove();
  return point;
}

function richCaretPoint(root, offset) {
  if (!root) return null;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let remaining = Math.max(0, offset || 0);
  let node = walker.nextNode();
  while (node) {
    const len = node.textContent.length;
    if (remaining <= len) {
      const range = document.createRange();
      range.setStart(node, remaining);
      range.collapse(true);
      const rect = range.getBoundingClientRect();
      const box = root.getBoundingClientRect();
      return { top: rect.top - box.top + root.scrollTop, left: rect.left - box.left + root.scrollLeft };
    }
    remaining -= len;
    node = walker.nextNode();
  }
  return { top: 8, left: 8 };
}

function placeRemoteCaret(wrap, point, name, color, fading) {
  if (!wrap || !point) return;
  const caret = document.createElement('div');
  caret.className = 'remote-caret' + (fading ? ' is-fading' : '');
  caret.style.top = `${Math.max(0, point.top)}px`;
  caret.style.left = `${Math.max(0, point.left)}px`;
  caret.style.borderColor = color;
  const tag = document.createElement('span');
  tag.className = 'remote-caret-name';
  tag.style.background = color;
  tag.textContent = name;
  caret.appendChild(tag);
  wrap.appendChild(caret);
}

function pruneRemoteDocCursors() {
  const now = Date.now();
  for (const [uid, row] of remoteDocCursors) {
    if (now - row.at > DOC_PRESENCE_TTL_MS) remoteDocCursors.delete(uid);
  }
}

function paintRemoteDocCursors() {
  pruneRemoteDocCursors();
  document.querySelectorAll('.remote-caret, .remote-cursor-badge').forEach(el => el.remove());
  document.querySelectorAll('.cell-remote-cursor').forEach(el => el.classList.remove('cell-remote-cursor'));
  document.querySelectorAll('.slide-thumb.remote-slide').forEach(el => el.classList.remove('remote-slide'));
  const bar = document.getElementById('docPresenceBar');
  const path = state.activeFile?.path;
  if (!bar || !path || docPresence.path !== path) {
    if (bar) { bar.hidden = true; bar.replaceChildren(); }
    return;
  }
  const chips = [];
  const now = Date.now();
  for (const [uid, row] of remoteDocCursors) {
    const age = now - row.at;
    if (age > DOC_PRESENCE_TTL_MS) continue;
    const fading = age > DOC_PRESENCE_TTL_MS - 5000;
    const name = presenceDisplayName(uid);
    const color = presenceColor(uid);
    const cursor = row.cursor || {};
    chips.push({ name, color, fading, label: describeDocCursor(cursor) });
    if (cursor.kind === 'sheet') {
      const inp = document.querySelector(`#sheetEditorRoot .sheet-cell-input[data-r="${cursor.row || 0}"][data-c="${cursor.col || 0}"]`);
      const td = inp?.parentElement;
      if (td) {
        td.classList.add('cell-remote-cursor');
        td.style.outlineColor = color;
        const badge = document.createElement('span');
        badge.className = 'remote-cursor-badge' + (fading ? ' is-fading' : '');
        badge.style.background = color;
        badge.textContent = name;
        td.appendChild(badge);
      }
    } else if (cursor.kind === 'deck') {
      const thumbs = document.querySelectorAll('.slide-thumb');
      thumbs[cursor.slide || 0]?.classList.add('remote-slide');
    } else if (cursor.kind === 'md' && cursor.field !== 'preview') {
      const ta = document.getElementById('liveMdEditor');
      placeRemoteCaret(ta?.closest('.doc-editor-wrap'), ta ? textareaCaretPoint(ta, cursor.offset || 0) : null, name, color, fading);
    } else if (cursor.kind === 'rdoc') {
      const ed = document.getElementById('richEd');
      placeRemoteCaret(ed?.closest('.doc-editor-wrap'), richCaretPoint(ed, cursor.offset || 0), name, color, fading);
    }
  }
  if (!chips.length) {
    bar.hidden = true;
    bar.replaceChildren();
    return;
  }
  bar.hidden = false;
  bar.innerHTML = chips.map(chip =>
    `<span class="doc-presence-chip${chip.fading ? ' is-fading' : ''}" data-ui-box="border-color:${chip.color}"><b>${esc(chip.name)}</b> · ${esc(chip.label)}</span>`
  ).join('');
  window.hydrateUiStyles?.(bar);
}

function handleRemoteDocPresence(spaceId, payload) {
  if (!payload || spaceId !== state.space || spaceId !== docPresence.space) return;
  if (!state.activeFile || state.activeFile.path !== docPresence.path) return;
  const from = payload.from;
  if (!from || from === state.me?.user_id) return;
  const cursor = payload.cursor;
  if (!cursor || typeof cursor !== 'object') return;
  remoteDocCursors.set(from, { cursor, at: Date.now() });
  paintRemoteDocCursors();
}

async function sendLocalDocPresence() {
  if (!isTeamSpace(docPresence.space) || !docPresence.path) return;
  const cursor = captureLocalDocCursor();
  if (!cursor) return;
  docPresence.lastSent = Date.now();
  try {
    await api(`/api/spaces/${encodeURIComponent(docPresence.space)}/live_doc/presence`, {
      method: 'POST',
      body: JSON.stringify({ path: docPresence.path, cursor }),
    });
  } catch (_) {}
}

function noteLocalDocActivity() {
  if (!docPresence.path || state.activeFile?.path !== docPresence.path) return;
  docPresence.lastLocalAt = Date.now();
  const wait = Math.max(0, DOC_PRESENCE_SEND_MS - (Date.now() - docPresence.lastSent));
  clearTimeout(docPresence.sendTimer);
  docPresence.sendTimer = setTimeout(() => { sendLocalDocPresence(); }, wait);
}

function bindDocPresenceUi() {
  if (window._docPresenceBound) return;
  window._docPresenceBound = true;
  const maybe = (ev) => {
    if (!docPresence.path || state.tab !== 'files' || state.activeFile?.path !== docPresence.path) return;
    const t = ev.target;
    if (!(t instanceof Element)) return;
    if (t.closest('#liveMdEditor, #richEd, #liveMdPreview, #sheetEditorRoot, #slTitle, #slBody, .slide-thumb, .deck-layout')) {
      noteLocalDocActivity();
    }
  };
  document.addEventListener('click', maybe, true);
  document.addEventListener('keyup', maybe, true);
  document.addEventListener('focusin', maybe, true);
  document.addEventListener('selectionchange', () => {
    if (!docPresence.path || state.tab !== 'files') return;
    const active = document.activeElement;
    if (active && (active.id === 'liveMdEditor' || active.id === 'richEd' || active.id === 'slTitle' || active.id === 'slBody' || active.classList?.contains('sheet-cell-input') || active.closest?.('#richEd'))) {
      noteLocalDocActivity();
    }
  });
  window._docPresenceExpiryTimer = setInterval(() => {
    if (remoteDocCursors.size) paintRemoteDocCursors();
  }, 1000);
}

async function startDocPresence(path) {
  bindDocPresenceUi();
  if (!isTeamSpace(state.space) || !path) {
    await stopDocPresence();
    return;
  }
  const same = docPresence.space === state.space && docPresence.path === path;
  if (!same) {
    await stopDocPresence();
    remoteDocCursors.clear();
    docPresence.space = state.space;
    docPresence.path = path;
    try {
      await api(`/api/spaces/${encodeURIComponent(state.space)}/live_doc/presence`, {
        method: 'POST',
        body: JSON.stringify({ path }),
      });
    } catch (_) {}
    api(`/api/spaces/${encodeURIComponent(state.space)}/members`).then(rows => {
      if (docPresence.space === state.space) state.spaceMembers = rows;
      paintRemoteDocCursors();
    }).catch(() => {});
  }
  paintRemoteDocCursors();
}

async function stopDocPresence() {
  const space = docPresence.space, path = docPresence.path;
  docPresence.space = null;
  docPresence.path = null;
  docPresence.lastLocalAt = 0;
  clearTimeout(docPresence.sendTimer);
  remoteDocCursors.clear();
  const bar = document.getElementById('docPresenceBar');
  if (bar) { bar.hidden = true; bar.replaceChildren(); }
  if (space && path && isTeamSpace(space)) {
    try {
      await api(`/api/spaces/${encodeURIComponent(space)}/live_doc/presence?path=${encodeURIComponent(path)}`, { method: 'DELETE' });
    } catch (_) {}
  }
}

async function saveLiveDocText(content) {
  if (!state.activeFile) return;
  try {
    await writeLiveDoc(state.space, state.activeFile.path, content);
    toast('Document saved');
  } catch (e) { toast(e.message, true); }
}
function addSlide() {
  state.deckData.push({ title: `Slide ${state.deckData.length + 1}`, body: '' });
  state.activeSlideIdx = state.deckData.length - 1;
  saveLiveDocText(JSON.stringify(state.deckData)).then(render);
}
function updateSlideStage() {
  const s = state.deckData[state.activeSlideIdx];
  const stage = document.getElementById('slideStage');
  if (stage && s) stage.innerHTML = `<h1 class="u-249d0105">${esc(s.title)}</h1><div class="u-fs-16">${renderMarkdown(s.body, state.activeFile?.path || '')}</div>`;
}
function openPresenter() {
  const ov = document.getElementById('presenterOverlay');
  ov.classList.remove('hidden');
  const draw = () => {
    const s = state.deckData[state.activeSlideIdx];
    ov.innerHTML = `
      <div class="row u-2dc1f9bf">
        <span class="mono muted">Slide ${state.activeSlideIdx + 1} / ${state.deckData.length}</span>
        <div class="row">
          <button data-ui-click="[&quot;uiPresenterDelta&quot;,-1]">← Prev</button>
          <button data-ui-click="[&quot;uiPresenterDelta&quot;,1]">Next →</button>
          <button class="danger" data-ui-click="[&quot;uiHidePresenter&quot;]">Exit (Esc)</button>
        </div>
      </div>
      <div class="u-98d427d5">
        <h1 class="u-dcc7e813">${esc(s.title)}</h1>
        <div class="u-d287e9df">${renderMarkdown(s.body, state.activeFile?.path || '')}</div>
      </div>`;
  };
  window._drawPresenter = draw;
  draw();
}
document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's' && state.tab === 'files' && state.activeFile) {
    e.preventDefault();
    const k = docKind(state.activeFile.path);
    if (k === 'md') saveLiveDocText(document.getElementById('liveMdEditor').value);
    else if (k === 'rdoc') saveLiveDocText(sanitizeRichHtml(document.getElementById('richEd').innerHTML));
    else if (k === 'sheet') saveLiveDocText(serializeSheetPayload());
    else if (k === 'deck') saveLiveDocText(JSON.stringify(state.deckData));
    return;
  }
  const ov = document.getElementById('presenterOverlay');
  if (ov && !ov.classList.contains('hidden')) {
    if (e.key === 'Escape') ov.classList.add('hidden');
    else if (e.key === 'ArrowRight') { state.activeSlideIdx = Math.min(state.deckData.length - 1, state.activeSlideIdx + 1); window._drawPresenter?.(); }
    else if (e.key === 'ArrowLeft') { state.activeSlideIdx = Math.max(0, state.activeSlideIdx - 1); window._drawPresenter?.(); }
  } else if (e.key === 'Escape' && !document.getElementById('modalBackdrop').classList.contains('hidden')) {
    closeModal();
  }
});
async function deleteFile(path) {
  await api(`/api/spaces/${encodeURIComponent(state.space)}/files?path=${encodeURIComponent(path)}`, { method: 'DELETE' });
  if (state.activeFile?.path === path) {
    stopDocPresence();
    state.activeFile = null;
  }
  render(); toast(`Deleted ${path}`);
}

function renderDiffHtml(diffText) {
  return String(diffText || '').split('\n').map(line => {
    if (line.startsWith('+') && !line.startsWith('+++')) return `<span class="diff-add">${esc(line)}</span>`;
    if (line.startsWith('-') && !line.startsWith('---')) return `<span class="diff-del">${esc(line)}</span>`;
    if (line.startsWith('@@')) return `<span class="diff-hunk">${esc(line)}</span>`;
    return esc(line);
  }).join('\n');
}

function gitCloneUrlFor(repoName) {
  const proto = window.location.protocol, host = window.location.host, tok = state.me?.git_token || '';
  return `${proto}//encollab:${tok}@${host}${accountBase}/git/${state.space}/${repoName}.git`;
}

function openCloneRepoModal(repoName) {
  const url = gitCloneUrlFor(repoName);
  const cmd = `git clone ${url}`;
  openModal(`
    <div class="row u-row-between u-mb-8">
      <h3 class="u-m-0">Clone ${esc(repoName)}</h3>
      <button class="sm" data-ui-click="[&quot;closeModal&quot;]">✕</button>
    </div>
    <label class="field-label">Clone URL</label>
    <div class="row">
      <input id="cloneUrlIn" class="mono" value="${esc(url)}" readonly data-ui-click="[&quot;uiSelectSelf&quot;,&quot;$el&quot;]" />
      <button class="sm primary" data-ui-click="[&quot;uiCopyInput&quot;,&quot;cloneUrlIn&quot;,&quot;Copied clone URL&quot;]">Copy</button>
    </div>
    <label class="field-label">Clone Command</label>
    <div class="row">
      <input id="cloneCmdIn" class="mono" value="${esc(cmd)}" readonly data-ui-click="[&quot;uiSelectSelf&quot;,&quot;$el&quot;]" />
      <button class="sm" data-ui-click="[&quot;uiCopyInput&quot;,&quot;cloneCmdIn&quot;,&quot;Copied git clone command&quot;]">Copy</button>
    </div>
    <div class="pii-banner u-8566b22b">
      <b>Recommended repo config:</b><br/>
      <code class="mono">git config user.name "anon" &amp;&amp; git config user.email "${esc(state.me.user_id.slice(0, 14))}@encollab.invalid"</code>
    </div>`);
}

function renderCommitRowHtml(c) {
  const spHref = state.space === state.me.user_id ? 'me' : state.space;
  const href = `#/${spHref}/git/${encodeURIComponent(state.activeRepo || '')}/commit/${encodeURIComponent(c.oid)}`;
  return `
    <div class="msg-item u-af43a5eb" data-ui-click="[&quot;uiOpenCommitFromRow&quot;,&quot;$event&quot;,&quot;${esc(c.oid)}&quot;]">
      <div class="row u-row-between">
        <a href="${esc(href)}" data-nav="${esc(href)}" class="u-b59a4174"><b>${esc(c.subject)}</b></a>
        <a class="mono u-accent" href="${esc(href)}" data-nav="${esc(href)}">${esc(c.oid.slice(0, 10))}</a>
      </div>
      <div class="mono muted">${esc(c.author)} · ${esc(c.date)}</div>
    </div>`;
}

function formatCommitDetailHtml(oid, rawShowText) {
  const txt = String(rawShowText || '');
  const diffIdx = txt.indexOf('\ndiff --git ');
  const headerPart = diffIdx >= 0 ? txt.slice(0, diffIdx) : txt;
  const patchPart = diffIdx >= 0 ? txt.slice(diffIdx + 1) : '';
  return `
    <div class="card">
      <div class="row-wrap u-row-between u-mb-10">
        <div class="row">
          <button class="sm" data-ui-click="[&quot;uiClearCommit&quot;]">← Back to Commits</button>
          <b>Commit</b>
          <span class="pill ok mono">${esc(oid.slice(0, 12))}</span>
        </div>
        <button class="sm" data-ui-click="[&quot;uiCopy&quot;,&quot;${esc(oid)}&quot;,&quot;Copied commit OID&quot;]">Copy Full Hash</button>
      </div>
      <div id="commitPrsBox" class="u-mb-8"></div>
      <div class="code-view u-e858d9ef">${esc(headerPart.trim())}</div>
      ${patchPart ? `<div class="code-view u-88379e94">${renderDiffHtml(patchPart)}</div>` : '<div class="muted">No file diff in this commit.</div>'}
    </div>`;
}

async function loadCommitPrBadges(spaceId, repoName, oid) {
  const box = document.getElementById('commitPrsBox');
  if (!box) return;
  try {
    const prs = await api(`/api/spaces/${encodeURIComponent(spaceId)}/git/${encodeURIComponent(repoName)}/commit_prs?oid=${encodeURIComponent(oid)}`);
    const curBox = document.getElementById('commitPrsBox');
    if (!curBox || state.activeCommitOid !== oid || state.activeRepo !== repoName) return;
    if (!prs || !prs.length) {
      curBox.innerHTML = '';
      return;
    }
    const spHref = spaceId === state.me.user_id ? 'me' : spaceId;
    curBox.innerHTML = `
      <div class="row-wrap u-a9b8ee5c">
        <span class="muted u-fs-12">Pull Request(s):</span>
        ${prs.map(pr => {
          const href = `#/${spHref}/pr/${encodeURIComponent(pr.pr_key)}`;
          const cls = pr.state === 'merged' ? 'ok' : (pr.state === 'open' ? 'warn' : 'danger');
          return `<a class="ref-pill" href="${esc(href)}" data-nav="${esc(href)}">#${esc(pr.pr_key)} · ${esc(pr.title)} <span class="pill ${cls} u-46cec891">${esc(pr.state.toUpperCase())}</span></a>`;
        }).join('')}
      </div>`;
  } catch (_) {}
}

async function loadMoreGitCommits(repoName, branch) {
  const gc = state.gitCommits;
  if (!gc || gc.loading || !gc.hasMore) return;
  gc.loading = true;
  const statusEl = document.getElementById('commitLoadStatus');
  if (statusEl) statusEl.textContent = 'Loading older commits...';
  try {
    const refParam = branch && branch !== 'HEAD' ? `ref=${encodeURIComponent(branch)}&` : '';
    const page = await api(`/api/spaces/${encodeURIComponent(state.space)}/git/${encodeURIComponent(repoName)}/commits?${refParam}offset=${gc.items.length}&limit=20`);
    gc.items.push(...page.commits);
    gc.total = page.total;
    gc.hasMore = page.has_more;
    const rowsEl = document.getElementById('commitListRows');
    if (rowsEl) rowsEl.insertAdjacentHTML('beforeend', page.commits.map(renderCommitRowHtml).join(''));
    if (statusEl) {
      statusEl.innerHTML = gc.hasMore
        ? `Showing ${gc.items.length} of ${gc.total} commits · <button class="sm" data-ui-click="[&quot;loadMoreGitCommits&quot;,&quot;${esc(repoName)}&quot;,&quot;${esc(branch)}&quot;]">Load 20 more</button>`
        : `Showing all ${gc.items.length} commit(s)`;
    }
  } catch (e) {
    toast(e.message, true);
  } finally {
    gc.loading = false;
  }
}

let gitRenderRequest = 0;
async function renderGit(el, snapshot) {
  if (!state.space.startsWith('t1')) {
    el.innerHTML = `<div class="card">Git repositories belong to a team. Open <button class="sm" data-ui-click="[&quot;switchTab&quot;,&quot;contacts&quot;]">Contacts &amp; Teams</button> to create or join a team, then switch to that team.</div>`;
    return;
  }
  const request = ++gitRenderRequest;

  // FOCUSED REPOSITORY BROWSER (completely separate from the repository list)
  if (state.activeRepo) {
    const repoEnc = encodeURIComponent(state.activeRepo);
    const files = state.activeRepoView === 'tree';
    const query = new URLSearchParams();
    if (state.activeGitBranch) query.set('branch', state.activeGitBranch);
    if (state.activeBlobPath) query.set('blob', state.activeBlobPath);
    else if (state.activeRepoPath) query.set('folder', state.activeRepoPath);
    const [page, prs] = snapshot ? [snapshot.page, snapshot.prs] : await Promise.all([
      api(`/api/spaces/${encodeURIComponent(state.space)}/git/${repoEnc}/${files ? 'browse?' + query : 'branches'}`),
      api(`/api/spaces/${encodeURIComponent(state.space)}/prs?repo=${repoEnc}`),
    ]);
    if (request !== gitRenderRequest || state.tab !== 'git') return;
    currentView.page = page;
    currentView.prs = prs;
    const branches = files ? page.branches : page;
    if (!state.activeGitBranch || (branches.length && !branches.some(b => b.name === state.activeGitBranch))) {
      state.activeGitBranch = (branches.find(b => b.is_head) || branches[0])?.name || 'HEAD';
    }
    const refParam = state.activeGitBranch && state.activeGitBranch !== 'HEAD'
      ? `ref=${encodeURIComponent(state.activeGitBranch)}`
      : '';
    const treePath = state.activeRepoPath || '';
    const openPrCount = prs.filter(p => p.state === 'open').length;

    let mainHtml = '';
    if (state.activeRepoView === 'prs') {
      if (state.activePrId) {
        const detail = currentView.pr = snapshot?.pr ?? await api(`/api/spaces/${encodeURIComponent(state.space)}/prs/${encodeURIComponent(state.activePrId)}`);
        const pr = detail.pr;
        const revHtml = detail.reviews.map(r => {
          const pillCls = r.verdict === 'approved' ? 'ok' : (r.verdict === 'changes_requested' ? 'danger' : '');
          const vLabel = r.verdict === 'approved' ? 'Approved' : (r.verdict === 'changes_requested' ? 'Changes requested' : 'Commented');
          return `
            <div class="msg-item u-4e420aff">
              <div class="row u-row-between">
                <span><b>${esc(resolveName(r.reviewer_id))}</b> <span class="pill ${pillCls}">${vLabel}</span></span>
                <span class="mono muted">${new Date(r.timestamp_ms).toLocaleString()}</span>
              </div>
              ${r.body_md ? `<div class="u-mt-4">${renderMarkdown(r.body_md, '')}</div>` : ''}
            </div>`;
        }).join('');
        const stateCls = pr.state === 'merged' ? 'ok' : (pr.state === 'open' ? 'warn' : 'danger');
        mainHtml = `
          <div class="card">
            <div class="row-wrap u-row-between u-mb-8">
              <div class="row">
                <button class="sm" data-ui-click="[&quot;uiClearPr&quot;]">← All Pull Requests</button>
                <span class="mono u-accent">#${esc(pr.pr_key)}</span>
                <b class="u-de00808e">${esc(pr.title)}</b>
                <span class="pill ${stateCls}">${esc(pr.state.toUpperCase())}</span>
              </div>
              <div class="row">
                ${pr.state === 'open' ? `
                  <button class="sm primary" data-ui-click="[&quot;mergePr&quot;,&quot;${esc(pr.pr_id)}&quot;]">Merge Pull Request</button>
                  <button class="sm danger" data-ui-click="[&quot;closePr&quot;,&quot;${esc(pr.pr_id)}&quot;]">Close PR</button>
                ` : ''}
              </div>
            </div>
            <div class="muted mono u-mb-8">
              Author: ${esc(resolveName(pr.author_id))} · <code>${esc(pr.source_branch)}</code> → <code>${esc(pr.target_branch)}</code> · Approvals: <b>${pr.approvals_count}</b>
              ${pr.merged_commit_oid ? ` · Merged commit: <code>${esc(pr.merged_commit_oid.slice(0, 12))}</code>` : ''}
            </div>
            ${pr.description_md ? `<div class="msg-item u-mb-10">${renderMarkdown(pr.description_md, '')}</div>` : ''}
            <h4>Reviews &amp; Approvals (${detail.reviews.length})</h4>
            ${revHtml || '<div class="muted u-mb-8">No reviews yet.</div>'}
            <div class="u-mt-10">
              <textarea id="prRevBody" rows="2" placeholder="Leave a review comment (supports #ENG-1 / #PR-1)..."></textarea>
              <div class="row-wrap u-mt-6">
                <button class="sm primary" data-ui-click="[&quot;submitPrReview&quot;,&quot;${esc(pr.pr_id)}&quot;,&quot;approved&quot;]">✓ Approve</button>
                <button class="sm danger" data-ui-click="[&quot;submitPrReview&quot;,&quot;${esc(pr.pr_id)}&quot;,&quot;changes_requested&quot;]">✕ Request Changes</button>
                <button class="sm" data-ui-click="[&quot;submitPrReview&quot;,&quot;${esc(pr.pr_id)}&quot;,&quot;commented&quot;]">Comment</button>
              </div>
            </div>
            ${detail.compare ? `
              <h4 class="u-mt-14">Commits Ahead (${detail.compare.commits_ahead.length}) &amp; Diff</h4>
              ${detail.compare.commits_ahead.map(c => `<div class="mono muted u-d44f6d7d">${esc(c.oid.slice(0, 10))} — ${renderMarkdown(c.subject, '')}</div>`).join('')}
              <div class="code-view u-mt-8">${renderDiffHtml(detail.compare.diff || '(No diff between branches)')}</div>
            ` : ''}
          </div>`;
      } else {
        mainHtml = `
          <div class="card row u-row-between">
            <b>Pull Requests — ${esc(state.activeRepo)}</b>
            <button class="sm primary" data-ui-click="[&quot;openCreatePrModal&quot;]">+ New Pull Request</button>
          </div>
          ${prs.map(p => {
            const stCls = p.state === 'merged' ? 'ok' : (p.state === 'open' ? 'warn' : 'danger');
            return `
              <div class="file-row" data-ui-click="[&quot;uiOpenPr&quot;,&quot;${esc(p.pr_key)}&quot;]">
                <div>
                  <span class="mono u-accent">#${esc(p.pr_key)}</span>
                  <b>${esc(p.title)}</b>
                  <span class="pill ${stCls}">${esc(p.state.toUpperCase())}</span>
                  <span class="pill ok">✓ ${p.approvals_count}</span>
                  <div class="mono muted u-c00d3912">${esc(p.source_branch)} → ${esc(p.target_branch)} · by ${esc(resolveName(p.author_id))}</div>
                </div>
                <button class="sm">Open</button>
              </div>`;
          }).join('') || '<div class="card muted">No pull requests yet. Create one between two branches!</div>'}`;
      }
    } else if (state.activeRepoView === 'branches') {
      mainHtml = `
        <div class="card row u-row-between">
          <b>Branches (${branches.length})</b>
          <button class="sm primary" data-ui-click="[&quot;openCreateBranchModal&quot;]">+ New Branch</button>
        </div>
        <div class="card">
          <table>
            <thead><tr><th>Branch</th><th>Last Commit</th><th>OID</th><th>Actions</th></tr></thead>
            <tbody>
              ${branches.map(b => `
                <tr>
                  <td><b>${esc(b.name)}</b> ${b.is_head ? '<span class="pill ok">HEAD</span>' : ''}</td>
                  <td>${renderMarkdown(b.last_subject, '')}</td>
                  <td class="mono muted">${esc(b.oid.slice(0, 10))}</td>
                  <td>
                    <button class="sm" data-ui-click="[&quot;uiOpenBranchTree&quot;,&quot;${esc(b.name)}&quot;]">Browse</button>
                    <button class="sm primary" data-ui-click="[&quot;openCreatePrModal&quot;,&quot;${esc(b.name)}&quot;]">Open PR</button>
                  </td>
                </tr>`).join('') || '<tr><td colspan="4" class="muted">No branches pushed yet.</td></tr>'}
            </tbody>
          </table>
        </div>`;
    } else if (state.activeRepoView === 'commits') {
      if (state.activeCommitOid) {
        const diff = await api(`/api/spaces/${encodeURIComponent(state.space)}/git/${repoEnc}/diff?oid=${encodeURIComponent(state.activeCommitOid)}`);
        mainHtml = formatCommitDetailHtml(state.activeCommitOid, diff);
      } else {
        const cQs = [refParam, 'offset=0', 'limit=20'].filter(Boolean).join('&');
        const page = await api(`/api/spaces/${encodeURIComponent(state.space)}/git/${repoEnc}/commits?${cQs}`);
        state.gitCommits = {
          key: `${state.space}:${state.activeRepo}:${state.activeGitBranch}`,
          items: page.commits || [],
          total: page.total || 0,
          hasMore: !!page.has_more,
          loading: false,
        };
        mainHtml = `
          <div class="card">
            <div id="commitListRows">
              ${state.gitCommits.items.map(renderCommitRowHtml).join('') || '<div class="muted">No commits on this branch yet.</div>'}
            </div>
            <div id="commitLoadStatus" class="muted u-b90a9750">
              ${state.gitCommits.hasMore
                ? `Showing ${state.gitCommits.items.length} of ${state.gitCommits.total} commits · <button class="sm" data-ui-click="[&quot;loadMoreGitCommits&quot;,&quot;${esc(state.activeRepo)}&quot;,&quot;${esc(state.activeGitBranch)}&quot;]">Load 20 more</button>`
                : (state.gitCommits.items.length ? `Showing all ${state.gitCommits.items.length} commit(s)` : '')}
            </div>
            <div id="commitScrollSentinel" class="u-1d906989"></div>
          </div>`;
      }
    } else if (state.activeBlobPath) {
      const blob = page.blob;
      const isMd = /\.(md|markdown)$/i.test(state.activeBlobPath);
      mainHtml = `
        <div class="card">
          <div class="row-wrap u-row-between u-mb-10">
            <div class="row">
              <button class="sm" data-ui-click="[&quot;uiClearBlob&quot;]">← Back to ${esc(treePath || 'root')}</button>
              <span class="mono"><b>${esc(state.activeBlobPath)}</b></span>
              <a download="${esc(state.activeBlobPath.split('/').pop())}" href="${accountBase}/api/spaces/${encodeURIComponent(state.space)}/git/${encodeURIComponent(state.activeRepo)}/download?ref=${encodeURIComponent(page.oid)}&amp;path=${encodeURIComponent(state.activeBlobPath)}">Download</a>
            </div>
            ${isMd ? `<button class="sm" data-ui-click="[&quot;uiToggleBlobRaw&quot;]">${state.gitBlobRaw ? 'Rendered Markdown' : 'View Raw'}</button>` : ''}
          </div>
          ${(isMd && !state.gitBlobRaw)
            ? `<div class="md-preview u-7382dcfc">${renderMarkdown(blob, '')}</div>`
            : `<div class="code-view u-07834bfd">${esc(blob)}</div>`}
        </div>`;
    } else {
      const tree = page.tree;
      let readmeHtml = '';
      if (!treePath) {
        const readmeEntry =
          tree.find(t => t.kind === 'blob' && /^readme\.md$/i.test(t.name)) ||
          tree.find(t => t.kind === 'blob' && /^readme\.txt$/i.test(t.name));
        if (readmeEntry) {
          const readmeTxt = page.readme || '';
          if (readmeTxt) {
            const isMd = /\.md$/i.test(readmeEntry.name);
            readmeHtml = `
              <div class="card">
                <div class="row u-99437b17">
                  <b>📖 ${esc(readmeEntry.name)}</b>
                  <button class="sm" data-ui-click="[&quot;uiOpenReadme&quot;,&quot;${esc(readmeEntry.name)}&quot;]">Open File</button>
                </div>
                ${isMd
                  ? `<div class="md-preview u-ee464f59">${renderMarkdown(readmeTxt, '')}</div>`
                  : `<div class="code-view u-7e1da21a">${esc(readmeTxt)}</div>`}
              </div>`;
          }
        }
      }
      const parentPath = treePath.includes('/') ? treePath.slice(0, treePath.lastIndexOf('/')) : '';
      mainHtml = `
        <div class="card">
          ${treePath ? `<div class="msg-item row u-b58bbda9" data-ui-click="[&quot;uiRepoPath&quot;,&quot;${esc(parentPath)}&quot;]"><span class="mono">⬆️ ..</span></div>` : ''}
          ${tree.map(t => {
            const fullPath = treePath ? `${treePath}/${t.name}` : t.name;
            return t.kind === 'tree'
              ? `<div class="msg-item row u-6274515c" data-ui-click="[&quot;uiRepoPath&quot;,&quot;${esc(fullPath)}&quot;]"><span class="mono">📁 ${esc(t.name)}/</span><button class="sm">Open</button></div>`
              : `<div class="msg-item row u-6274515c" data-ui-click="[&quot;uiOpenBlob&quot;,&quot;${esc(fullPath)}&quot;]"><span class="mono">📄 ${esc(t.name)}</span><button class="sm">View</button></div>`;
          }).join('') || '<div class="muted">Empty repository tree (push a commit to populate).</div>'}
        </div>
        ${readmeHtml}`;
    }

    window._activeRepoBranches = branches;
    el.innerHTML = `
      <div class="card file-topbar">
        <div class="row-wrap">
          <button class="sm" data-ui-click="[&quot;uiCloseRepo&quot;]">← Back to Repositories</button>
          <b>${esc(state.activeRepo)}</b>
          ${branches.length ? `
            <select data-ui-change="[&quot;uiGitBranch&quot;,&quot;$value&quot;]" class="u-d32a10ce">
              ${branches.map(b => `<option value="${esc(b.name)}" ${b.name === state.activeGitBranch ? 'selected' : ''}>⎇ ${esc(b.name)}</option>`).join('')}
            </select>` : ''}
          ${treePath ? `<span class="mono muted">/ ${esc(treePath)}</span>` : ''}
        </div>
        <div class="row-wrap">
          <button class="sm" data-ui-click="[&quot;openCloneRepoModal&quot;,&quot;${esc(state.activeRepo)}&quot;]">📋 Clone</button>
          <button class="sm ${state.activeRepoView === 'tree' ? 'primary' : ''}" data-ui-click="[&quot;uiRepoView&quot;,&quot;tree&quot;]">Files</button>
          <button class="sm ${state.activeRepoView === 'commits' ? 'primary' : ''}" data-ui-click="[&quot;uiRepoView&quot;,&quot;commits&quot;]">Commits</button>
          <button class="sm ${state.activeRepoView === 'branches' ? 'primary' : ''}" data-ui-click="[&quot;uiRepoView&quot;,&quot;branches&quot;]">Branches (${branches.length})</button>
          <button id="prTab" class="sm ${state.activeRepoView === 'prs' ? 'primary' : ''}" data-ui-click="[&quot;uiRepoView&quot;,&quot;prs&quot;]">Pull Requests (${openPrCount})</button>
        </div>
      </div>
      ${mainHtml}`;

    if (state.activeRepoView === 'commits' && state.activeCommitOid) {
      loadCommitPrBadges(state.space, state.activeRepo, state.activeCommitOid);
    }
    if (state.activeRepoView === 'commits' && !state.activeCommitOid && state.gitCommits?.hasMore) {
      const sentinel = document.getElementById('commitScrollSentinel');
      const rootEl = document.getElementById('content');
      if (sentinel && rootEl) {
        const repoSnap = state.activeRepo, branchSnap = state.activeGitBranch;
        if (window._commitIo) window._commitIo.disconnect();
        window._commitIo = new IntersectionObserver((entries) => {
          if (entries.some(e => e.isIntersecting)) loadMoreGitCommits(repoSnap, branchSnap);
        }, { root: rootEl, rootMargin: '160px' });
        window._commitIo.observe(sentinel);
        rootEl.onscroll = () => {
          if (state.tab === 'git' && state.activeRepo === repoSnap && state.activeRepoView === 'commits' && !state.activeCommitOid && state.gitCommits?.hasMore) {
            if (rootEl.scrollTop + rootEl.clientHeight >= rootEl.scrollHeight - 160) {
              loadMoreGitCommits(repoSnap, branchSnap);
            }
          }
        };
      }
    } else {
      const rootEl = document.getElementById('content');
      if (rootEl) rootEl.onscroll = null;
    }
    return;
  }

  // REPOSITORY LIST VIEW
  const repos = currentView.repos = snapshot?.repos ?? await api(`/api/spaces/${encodeURIComponent(state.space)}/git/repos`);
  if (request !== gitRenderRequest || state.tab !== 'git') return;
  el.innerHTML = `
    <div class="pii-banner">
      <b>Privacy Warning (Git PII):</b> Git embeds <code>user.name</code> and <code>user.email</code> in every commit object. Set pseudonymous repo-local config before committing:<br/>
      <code class="mono">git config user.name "anon" &amp;&amp; git config user.email "${esc(state.me.user_id.slice(0, 14))}@encollab.invalid"</code>
      <div class="u-mt-6"><a href="${accountBase}/api/git/pre-commit-hook" download="pre-commit">Download PII-check pre-commit hook</a> <button class="sm" data-ui-click="[&quot;gitPrivacyDismiss&quot;]">Dismiss</button></div>
    </div>
    <div class="card row"><button class="primary" data-ui-click="[&quot;openCreateRepoModal&quot;]">+ Create Encrypted Git Repo</button></div>
    ${repos.map(r => `
      <div class="card row u-row-between">
        <div data-ui-click="[&quot;uiOpenRepo&quot;,&quot;${esc(r.repo_name)}&quot;]">
          <b>${esc(r.repo_name)}</b>${r.description ? ` — <span class="muted">${esc(r.description)}</span>` : ''}
        </div>
        <div class="row">
          <button class="sm" data-ui-click="[&quot;openCloneRepoModal&quot;,&quot;${esc(r.repo_name)}&quot;]">Clone</button>
          <button class="sm primary" data-ui-click="[&quot;uiOpenRepo&quot;,&quot;${esc(r.repo_name)}&quot;]">Browse</button>
        </div>
      </div>`).join('') || '<div class="card muted">No repositories yet.</div>'}`;
}

function gitPrivacyDismiss() {
  localStorage.setItem(PII_DISMISS_KEY,'1');
  document.styleSheets[0].addRule('.pii-banner','display: none;');
}
if(localStorage.getItem(PII_DISMISS_KEY) === '1') gitPrivacyDismiss();

function openCreateBranchModal() {
  const branches = window._activeRepoBranches || [];
  openModal(`
    <h3>Create Branch in ${esc(state.activeRepo)}</h3>
    <label class="field-label">New Branch Name</label><input id="nbName" placeholder="feature/auth" autofocus />
    <label class="field-label">Branch From</label>
    <select id="nbFrom">
      ${branches.map(b => `<option value="${esc(b.name)}" ${b.name === state.activeGitBranch ? 'selected' : ''}>${esc(b.name)}</option>`).join('')}
    </select>
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitCreateBranch&quot;]">Create Branch</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}
async function submitCreateBranch() {
  const name = document.getElementById('nbName').value.trim();
  const from_ref = document.getElementById('nbFrom').value;
  if (!name) return;
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/git/${encodeURIComponent(state.activeRepo)}/branches`, {
      method: 'POST', body: JSON.stringify({ name, from_ref })
    });
    closeModal(); state.activeGitBranch = name; render(); toast(`Created branch ${name}`);
  } catch (e) { toast(e.message, true); }
}

async function prefillPrFromLatestCommit(branch, force = false) {
  const titleEl = document.getElementById('prTitle');
  const descEl = document.getElementById('prDesc');
  if (!titleEl || !descEl || !branch) return;
  try {
    const page = await api(`/api/spaces/${encodeURIComponent(state.space)}/git/${encodeURIComponent(state.activeRepo)}/commits?ref=${encodeURIComponent(branch)}&offset=0&limit=1`);
    const latest = page.commits?.[0];
    if (!latest) return;
    if (force || titleEl.dataset.autoFilled !== '0') {
      titleEl.value = latest.subject || '';
      titleEl.dataset.autoFilled = '1';
    }
    if (force || descEl.dataset.autoFilled !== '0') {
      descEl.value = (latest.body || '').trim();
      descEl.dataset.autoFilled = '1';
    }
  } catch (_) {}
}

function openCreatePrModal(defaultSource = '') {
  const branches = window._activeRepoBranches || [];
  const srcDef = defaultSource || state.activeGitBranch || branches[0]?.name || 'main';
  const dstDef = (branches.find(b => b.is_head) || branches[0])?.name || 'main';
  openModal(`
    <h3>Open Pull Request — ${esc(state.activeRepo)}</h3>
    <div class="split">
      <div><label class="field-label">Source Branch</label>
        <select id="prSrc" data-ui-change="[&quot;prefillPrFromLatestCommit&quot;,&quot;$value&quot;,false]">${branches.map(b => `<option value="${esc(b.name)}" ${b.name === srcDef ? 'selected' : ''}>${esc(b.name)}</option>`).join('')}</select>
      </div>
      <div><label class="field-label">Target Branch</label>
        <select id="prDst">${branches.map(b => `<option value="${esc(b.name)}" ${b.name === dstDef ? 'selected' : ''}>${esc(b.name)}</option>`).join('')}</select>
      </div>
    </div>
    <label class="field-label">Title</label><input id="prTitle" placeholder="Implement feature X (#ENG-1)" autofocus />
    <label class="field-label">Description (type # for Issues/PRs)</label><textarea id="prDesc" rows="4" placeholder="Fixes #..."></textarea>
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitCreatePr&quot;]">Create Pull Request</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
  document.getElementById('prTitle')?.addEventListener('input', e => { e.target.dataset.autoFilled = '0'; });
  document.getElementById('prDesc')?.addEventListener('input', e => { e.target.dataset.autoFilled = '0'; });
  prefillPrFromLatestCommit(srcDef, true);
}
async function submitCreatePr() {
  const title = document.getElementById('prTitle').value.trim();
  if (!title) return;
  try {
    const res = await api(`/api/spaces/${encodeURIComponent(state.space)}/prs`, {
      method: 'POST',
      body: JSON.stringify({
        repo_name: state.activeRepo,
        title,
        description_md: document.getElementById('prDesc').value,
        source_branch: document.getElementById('prSrc').value,
        target_branch: document.getElementById('prDst').value,
      })
    });
    closeModal();
    await refreshAllRefs();
    state.activeRepoView = 'prs';
    state.activePrId = res.pr_key;
    render();
    toast(`Opened #${res.pr_key}`);
  } catch (e) { toast(e.message, true); }
}
async function submitPrReview(prId, verdict) {
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/prs/${encodeURIComponent(prId)}/review`, {
      method: 'POST',
      body: JSON.stringify({ verdict, body_md: document.getElementById('prRevBody')?.value || '' })
    });
    render();
    toast(`Submitted review (${verdict})`);
  } catch (e) { toast(e.message, true); }
}
async function mergePr(prId) {
  try {
    const res = await api(`/api/spaces/${encodeURIComponent(state.space)}/prs/${encodeURIComponent(prId)}/merge`, { method: 'POST', body: '{}' });
    await refreshAllRefs();
    render();
    toast(`Merged into target branch (${res.merged_commit_oid.slice(0, 10)})`);
  } catch (e) { toast('Merge failed: ' + e.message, true); }
}
async function closePr(prId) {
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/prs/${encodeURIComponent(prId)}/close`, { method: 'POST', body: '{}' });
    await refreshAllRefs();
    render();
    toast('Pull request closed');
  } catch (e) { toast(e.message, true); }
}
function openCreateRepoModal() {
  openModal(`
    <h3>Create Encrypted Git Repository</h3>
    <label class="field-label">Repository Name</label><input id="nrName" placeholder="backend" autofocus />
    <label class="field-label">Description</label><input id="nrDesc" placeholder="Encrypted team repository" />
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitCreateRepo&quot;]">Create Repository</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
  document.getElementById('nrName').addEventListener('keydown', e => { if (e.key === 'Enter') submitCreateRepo(); });
}
async function submitCreateRepo() {
  const input = document.getElementById('nrName');
  const name = input?.value.trim();
  if (!name || input.disabled) return;
  const submit = input.parentElement.querySelector('button.primary');
  input.disabled = true;
  if (submit) submit.disabled = true;
  try {
    await api(`/api/spaces/${encodeURIComponent(state.space)}/git/repos`, {
      method: 'POST', body: JSON.stringify({ repo_name: name, description: document.getElementById('nrDesc').value.trim() })
    });
    if (document.getElementById('nrName') === input) closeModal();
    render();
    toast(`Repository ready: ${name}`);
  } catch (e) {
    input.disabled = false;
    if (submit) submit.disabled = false;
    toast(e.message, true);
  }
}

// ============================================================================
// 6. CONTACTS, TEAMS, SECURITY & OWNER ADMIN
// ============================================================================

async function renderContacts(el) {
  let teamMembersHtml = '';
  let teamSettingsHtml = '';
  if (state.space.startsWith('t1')) {
    const [tm, ws] = await Promise.all([
      api(`/api/teams/${encodeURIComponent(state.space)}/members`),
      api(`/api/spaces/${encodeURIComponent(state.space)}/workspace`).catch(() => null),
    ]);
    const contactOpts = state.contacts
      .filter(c => c.user_id !== state.me.user_id && !tm.members.some(m => m.user_id === c.user_id))
      .map(c => `<option value="${esc(c.user_id)}">${esc(c.display_name)} (${esc(c.user_id.slice(0, 12))}...)</option>`)
      .join('');
    teamMembersHtml = `
      <div class="card">
        <h4>Team Members — ${esc(spaceLabel(state.space))} <span class="pill ok">PTK Epoch ${tm.current_epoch}</span></h4>
        <table>
          <thead><tr><th>Member</th><th>UserID</th><th>Role</th><th>Actions</th></tr></thead>
          <tbody>
            ${tm.members.map(m => `
              <tr>
                <td>${esc(resolveName(m.user_id))}</td>
                <td class="mono">${esc(m.user_id)}</td>
                <td>
                  ${m.user_id !== state.me.user_id ? `
                    <select data-ui-change="[&quot;changeMemberRole&quot;,&quot;${esc(m.user_id)}&quot;,&quot;$value&quot;]" class="u-bbd5bebc">
                      ${['view_only', 'write', 'admin'].map(r => `<option value="${r}" ${r === m.role ? 'selected' : ''}>${r}</option>`).join('')}
                    </select>` : `<span class="tag">${esc(m.role)}</span>`}
                </td>
                <td>${m.user_id !== state.me.user_id ? `<button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Remove Member&quot;,&quot;Remove ${esc(m.user_id)} and rotate team PTK?&quot;,&quot;Remove &amp; Rotate Key&quot;,&quot;removeMemberById&quot;,&quot;${esc(m.user_id)}&quot;]">Remove &amp; Rotate Key</button>` : '<span class="muted">(you)</span>'}</td>
              </tr>`).join('')}
          </tbody>
        </table>
        <div class="row-wrap u-mt-10">
          ${contactOpts ? `<select data-ui-change="[&quot;uiFillInput&quot;,&quot;mUid&quot;,&quot;$value&quot;]" class="u-w-220"><option value="">Pick from contacts...</option>${contactOpts}</select>` : ''}
          <input id="mUid" placeholder="Member UserID (u1...)" class="u-6c0d09d5" />
          <select id="mRole" class="u-c6fffdfe"><option value="write">write</option><option value="view_only">view_only</option><option value="admin">admin</option></select>
          <button class="primary" data-ui-click="[&quot;addMember&quot;]">Add Member</button>
        </div>
      </div>`;
    if (ws) {
      teamSettingsHtml = `
        <div class="card">
          <h4>Team Settings (Encrypted Metadata)</h4>
          <div class="split">
            <div><label class="field-label">Team Name</label><input id="wsName" value="${esc(ws.name)}" /></div>
            <div><label class="field-label">Issue Prefix</label><input id="wsPrefix" value="${esc(ws.issue_prefix)}" /></div>
          </div>
          <label class="field-label">Description</label><input id="wsDesc" value="${esc(ws.description)}" />
          <label class="field-label" for="wsIssueFields">New issue fields (comma-separated)</label>
          <input id="wsIssueFields" placeholder="Location, Cost center" value="${esc((ws.issue_fields || []).join(', '))}">
          <label class="field-label">Kanban Columns (comma-separated)</label><input id="wsCols" value="${esc((ws.kanban_columns || []).join(', '))}" />
          <button class="sm primary u-mt-10" data-ui-click="[&quot;saveWorkspaceMeta&quot;]">Save Team Settings</button>
        </div>`;
    }
  }
  el.innerHTML = `
    <div class="card row u-row-between">
      <div><b>Your Shareable UserID:</b> <span class="mono">${esc(state.me.user_id)}</span></div>
      <button class="sm primary" data-ui-click="[&quot;uiCopy&quot;,&quot;${esc(state.me.user_id)}&quot;,&quot;Copied your UserID&quot;]">Copy UserID</button>
    </div>
    <div class="card">
      <h4>Create Team (super / owner)</h4>
      <div class="row">
        <input id="tName" placeholder="Team name (encrypted)" />
        <input id="tPrefix" placeholder="Issue prefix (e.g. PLA)" class="u-28c0f6ec" />
        <button class="primary" data-ui-click="[&quot;createTeam&quot;]">Create Team</button>
      </div>
    </div>
    ${teamMembersHtml}
    ${teamSettingsHtml}
    <div class="card">
      <h4>Contacts &amp; Sealed Contact Requests</h4>
      <div class="row u-mb-10">
        <input id="cUid" placeholder="Target UserID (u1...)" />
        <input id="cNote" placeholder="Short encrypted note" />
        <button data-ui-click="[&quot;sendContactReq&quot;]">Send Sealed Request</button>
        <button data-ui-click="[&quot;pullInbox&quot;]">Pull Inbox</button>
      </div>
      <table>
        <thead><tr><th>Display Name</th><th>UserID</th><th>Status</th><th>Note</th><th>Actions</th></tr></thead>
        <tbody>${state.contacts.map(c => `
          <tr>
            <td><b>${esc(c.display_name)}</b></td>
            <td class="mono">${esc(c.user_id)}</td>
            <td><span class="pill ${c.accepted ? 'ok' : 'warn'}">${c.accepted ? 'accepted' : 'pending'}</span></td>
            <td>${esc(c.note)}</td>
            <td>${(!c.accepted && c.user_id !== state.me.user_id) ? `<div class="row-wrap"><button class="sm primary" data-ui-click="[&quot;acceptContactReqById&quot;,&quot;${esc(c.user_id)}&quot;]">Accept</button><button class="sm" data-ui-click="[&quot;ignoreContactReqById&quot;,&quot;${esc(c.user_id)}&quot;]">Ignore</button><button class="sm danger" data-ui-click="[&quot;deleteContactReqById&quot;,&quot;${esc(c.user_id)}&quot;]">Delete</button></div>` : '—'}</td>
          </tr>`).join('')}</tbody>
      </table>
    </div>`;
  ['tName', 'tPrefix'].forEach(id => {
    document.getElementById(id)?.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); createTeam(); } });
  });
  const tName = document.getElementById('tName');
  const tPrefix = document.getElementById('tPrefix');
  if (tName && tPrefix) {
    tPrefix.dataset.manual = '';
    tName.addEventListener('input', () => {
      if (tPrefix.dataset.manual === '1') return;
      tPrefix.value = tName.value.trim() ? defaultIssuePrefix(tName.value) : '';
    });
    tPrefix.addEventListener('input', () => {
      tPrefix.dataset.manual = tPrefix.value.trim() ? '1' : '';
    });
  }
  document.getElementById('mUid')?.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); addMember(); } });
  ['wsName', 'wsPrefix', 'wsDesc', 'wsCols'].forEach(id => {
    document.getElementById(id)?.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); saveWorkspaceMeta(); } });
  });
  ['cUid', 'cNote'].forEach(id => {
    document.getElementById(id)?.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); sendContactReq(); } });
  });
}
async function changeMemberRole(uid, role) {
  try {
    await api(`/api/teams/${encodeURIComponent(state.space)}/members/role`, { method: 'POST', body: JSON.stringify({ user_id: uid, role }) });
    toast(`Updated member role to ${role}`); await refreshSpaces(); render();
  } catch (e) { toast(e.message, true); }
}
async function saveWorkspaceMeta() {
  try {
    const cols = document.getElementById('wsCols').value.split(',').map(s => s.trim()).filter(Boolean);
    await api(`/api/spaces/${encodeURIComponent(state.space)}/workspace`, {
      method: 'POST',
      body: JSON.stringify({
        name: document.getElementById('wsName').value.trim(),
        description: document.getElementById('wsDesc').value.trim(),
        issue_prefix: document.getElementById('wsPrefix').value.trim() || defaultIssuePrefix(document.getElementById('wsName').value),
        issue_fields: [...new Set(document.getElementById('wsIssueFields').value.split(',').map(f=>f.trim()).filter(f=>f && f!==ISSUE_DUE))],
        kanban_columns: cols.length ? cols : ['Backlog', 'In Progress', 'Review', 'Done'],
      })
    });
    await refreshSpaces(); render(); toast('Team settings saved');
  } catch (e) { toast(e.message, true); }
}
async function acceptContactReqById(uid) {
  const c = state.contacts.find(x => x.user_id === uid);
  const displayName = c ? c.display_name : uid;
  try {
    await api('/api/contacts/accept', { method: 'POST', body: JSON.stringify({ target_user_id: uid, display_name: displayName }) });
    await refreshSpaces(); render(); toast(`Accepted ${displayName}`);
  } catch (e) { toast(e.message, true); }
}
async function ignoreContactReqById(uid) {
  const c = state.contacts.find(x => x.user_id === uid);
  const displayName = c ? c.display_name : uid;
  try {
    await api('/api/contacts/ignore', { method: 'POST', body: JSON.stringify({ target_user_id: uid }) });
    await refreshSpaces(); render(); toast(`Ignored ${displayName}`);
  } catch (e) { toast(e.message, true); }
}
async function deleteContactReqById(uid) {
  const c = state.contacts.find(x => x.user_id === uid);
  const displayName = c ? c.display_name : uid;
  try {
    await api('/api/contacts/delete', { method: 'POST', body: JSON.stringify({ target_user_id: uid }) });
    await refreshSpaces(); render(); toast(`Deleted contact request from ${displayName}`);
  } catch (e) { toast(e.message, true); }
}
async function createTeam() {
  const name = document.getElementById('tName').value.trim();
  if (!name) return;
  try {
    const typedPrefix = document.getElementById('tPrefix').value.trim();
    const res = await api('/api/teams', { method: 'POST', body: JSON.stringify({ name, description: '', issue_prefix: typedPrefix || defaultIssuePrefix(name) }) });
    state.space = res.team_id; await refreshSpaces(); render(); toast(`Created team "${name}"`);
  } catch (e) { toast(e.message, true); }
}
async function addMember() {
  const uid = document.getElementById('mUid').value.trim();
  if (!uid) return;
  try {
    await api(`/api/teams/${encodeURIComponent(state.space)}/members/add`, { method: 'POST', body: JSON.stringify({ user_id: uid, role: document.getElementById('mRole').value }) });
    toast('Member added & PTK wrapped to their PQ key'); await refreshSpaces(); render();
  } catch (e) { toast(e.message, true); }
}
async function removeMemberById(uid) {
  try {
    const res = await api(`/api/teams/${encodeURIComponent(state.space)}/members/remove`, { method: 'POST', body: JSON.stringify({ user_id: uid }) });
    toast(`Member removed; PTK rotated to epoch ${res.new_epoch}`); await refreshSpaces(); render();
  } catch (e) { toast(e.message, true); }
}
async function sendContactReq() {
  try {
    await api('/api/contacts/request', { method: 'POST', body: JSON.stringify({ target_user_id: document.getElementById('cUid').value.trim(), note: document.getElementById('cNote').value }) });
    toast('Anonymous sealed contact request sent');
  } catch (e) { toast(e.message, true); }
}
async function pullInbox() {
  const n = await api('/api/inbox/pull', { method: 'POST' });
  await refreshSpaces(); render(); toast(`Pulled ${n} sealed inbox message(s)`);
}

async function renderSecurity(el) {
  const d = await api('/api/devices');
  el.innerHTML = `
    <div class="card">
      <h4>Identity &amp; Transparency Log</h4>
      <div class="mono"><b>UserID:</b> ${esc(state.me.user_id)}</div>
      <div class="mono"><b>Current DeviceID:</b> ${esc(d.current_device_id)}</div>
      <div class="mono"><b>PUK Generation:</b> ${d.current_puk_gen}</div>
      <div class="mono"><b>Pinned Merkle Tree Size:</b> ${d.merkle_tree_size}</div>
      <div class="mono"><b>Pinned Merkle Root:</b> ${esc(d.merkle_root_hex)}</div>
    </div>
    <div class="card">
      <h4>Authorized Devices (User SigChain)</h4>
      <table>
        <thead><tr><th>DeviceID</th><th>Status</th><th>Action</th></tr></thead>
        <tbody>
          ${d.active_devices.map(did => `
            <tr>
              <td class="mono">${esc(did)}</td>
              <td><span class="pill ok">active</span></td>
              <td>${did === d.current_device_id ? '<span class="muted">(this device)</span>' : `<button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Revoke Device&quot;,&quot;Revoke ${esc(did)} and rotate PUK?&quot;,&quot;Revoke &amp; Rotate PUK&quot;,&quot;revokeDevice&quot;,&quot;${esc(did)}&quot;]">Revoke &amp; Rotate PUK</button>`}</td>
            </tr>`).join('')}
          ${d.revoked_devices.map(did => `<tr><td class="mono muted">${esc(did)}</td><td><span class="pill danger">revoked</span></td><td class="muted">—</td></tr>`).join('')}
        </tbody>
      </table>
    </div>
    <div class="card">
      <h4>Pair by QR code</h4>
      <p>Choose Pair Device on your new device and select a picture of this code. It expires after three minutes.</p>
      <button class="primary" data-ui-click="[&quot;generatePairQr&quot;]">Generate QR code</button>
      <h4>Manual pairing</h4>
      <p class="muted u-mt-0">On your new device, choose <b>Pair Device</b> at setup, paste the Pairing Request below, click the verify & generate button, confirm the 8-char SAS code matches, and send the sealed Approval Bundle back.</p>
      <textarea id="pairReqIn" rows="3" placeholder="Paste Pairing Request from new device..."></textarea>
      <button class="sm primary u-mt-8" data-ui-click="[&quot;approvePairing&quot;]">Verify &amp; Generate Sealed Approval</button>
      <div id="pairApproveOut" class="u-82ab29cf">
        <div class="mono u-dcd4e13b" id="pairApproveSas"></div>
        <textarea id="pairApproveBundle" rows="3" readonly></textarea>
        <button class="sm u-mt-4" data-ui-click="[&quot;uiCopyInput&quot;,&quot;pairApproveBundle&quot;,&quot;Copied sealed approval bundle&quot;]">Copy Approval Bundle</button>
      </div>
    </div>
    <div class="card">
      <h4>Endpoint Auto-Unlock (Trusted Devices Only)</h4>
      <div class="row-wrap u-row-between">
        <div>
          Status: ${d.passphrase_required === false
            ? '<span class="pill warn">No passphrase on this device</span>'
            : d.autounlock_enabled
            ? '<span class="pill warn">Auto-Unlock Enabled (unattended restart)</span>'
            : '<span class="pill ok">Passphrase Required (Argon2id Protected)</span>'}
          <div class="muted u-70179e30">
            ${d.passphrase_required === false
              ? 'This device was set up without a passphrase, so it unlocks from a local keyfile. Use only on a trusted, full-disk-encrypted machine.'
              : 'When enabled, restarts bypass the slow Argon2id passphrase check using a local <code>0600</code> keyfile. Only use on trusted, full-disk-encrypted machines.'}
          </div>
        </div>
        ${d.passphrase_required === false
          ? ''
          : d.autounlock_enabled
          ? `<button class="sm primary" data-ui-click="[&quot;setAutoUnlock&quot;,false]">Disable Auto-Unlock</button>`
          : `<button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Enable Auto-Unlock on Trusted Endpoint?&quot;,&quot;WARNING: This stores the local keystore unlock key in autounlock.key (mode 0600) in your client data directory. Anyone who can read that file or Docker volume can access your account and decrypt your data without a passphrase. Only enable on a trusted endpoint.&quot;,&quot;I Understand — Enable Auto-Unlock&quot;,&quot;setAutoUnlock&quot;,true]">Enable Auto-Unlock</button>`}
      </div>
    </div>
    <div class="card">
      <h4>OS Notifications</h4>
      ${navigator.userAgent.includes(' EncollabAndroid/') ?
        '<a href="/android-notifications">Android notifications and background connection</a>' : `
      <div class="row-wrap u-row-between">
        <div>
          Status: ${osNotificationsEnabled()
            ? '<span class="pill ok">On for this browser</span>'
            : '<span class="pill warn">Off for this browser</span>'}
          <div class="muted u-70179e30">
            Local toggle for desktop notifications about messages, team changes, and calendar reminders. In-app alerts still appear when this is off.
          </div>
        </div>
        ${osNotificationsEnabled()
          ? `<button class="sm" data-ui-click="[&quot;toggleOsNotifications&quot;,false]">Turn off OS notifications</button>`
          : `<button class="sm primary" data-ui-click="[&quot;toggleOsNotifications&quot;,true]">Turn on OS notifications</button>`}
      </div>
    `}
    </div>
    <div class="card">
      <h4>Encrypted Snapshot Compaction (${esc(spaceLabel(state.space))})</h4>
      <p class="muted u-mt-0">Upload a signed, epoch-encrypted state snapshot so new joiners fast-sync without replaying full history.</p>
      <button class="primary" data-ui-click="[&quot;triggerSnapshot&quot;]">Create &amp; Upload Signed Snapshot</button>
    </div>`;
}
async function toggleOsNotifications(enabled) {
  setOsNotificationsEnabled(enabled);
  if (enabled) {
    const granted = await ensureOsNotificationPermission();
    toast(granted ? 'OS notifications enabled on this browser' : 'OS notifications enabled, but the browser has not granted permission');
  } else {
    toast('OS notifications turned off on this browser');
  }
  render();
}
async function setAutoUnlock(enabled) {
  try {
    await api('/api/security/autounlock', { method: 'POST', body: JSON.stringify({ enabled }) });
    toast(enabled ? 'Auto-unlock enabled for trusted endpoint' : 'Auto-unlock disabled; passphrase required on restart');
    render();
  } catch (e) { toast(e.message, true); }
}
async function approvePairing() {
  const req = document.getElementById('pairReqIn').value.trim();
  if (!req) return;
  try {
    const res = await api('/api/devices/pair/approve', { method: 'POST', body: JSON.stringify({ request_b64: req }) });
    document.getElementById('pairApproveOut').style.display = 'block';
    document.getElementById('pairApproveSas').textContent = `Confirm SAS matches new device: ${res.sas_code}`;
    document.getElementById('pairApproveBundle').value = res.approval_b64;
    toast('Device provisioned on SigChain');
  } catch (e) { toast(e.message, true); }
}
async function revokeDevice(did) {
  try {
    const r = await api(`/api/devices/${encodeURIComponent(did)}/revoke`, { method: 'POST' });
    toast(`Device revoked; PUK rotated to generation ${r.new_puk_gen}`); render();
  } catch (e) { toast(e.message, true); }
}
async function triggerSnapshot() {
  try {
    const r = await api(`/api/spaces/${encodeURIComponent(state.space)}/snapshot`, { method: 'POST' });
    toast(`Signed encrypted snapshot uploaded up to seq=${r.up_to_seq}`);
  } catch (e) { toast(e.message, true); }
}

async function renderAdmin(el) {
  const [invites, users, teams] = await Promise.all([
    api('/api/admin/invites'),
    api('/api/admin/users'),
    api('/api/admin/teams'),
  ]);
  const now = Date.now();
  if (!invites.some(inv => inv.invite_id === window._lastCreatedInvite?.invite_id && !inv.disabled)) {
    window._lastCreatedInvite = null;
  }
  const newCode = window._lastCreatedInvite;
  el.innerHTML = `
    <div class="card">
      <div class="row-wrap">
        <h4>Owner Admin — Invites</h4>
        <button class="sm danger" data-ui-click="[&quot;adminDeleteExpiredInvites&quot;]">Delete expired invites</button>
      </div>
      <div class="invite-create-form u-mb-10">
        <div class="invite-create-field">
          <label class="field-label" for="invRole">Role</label>
          <select id="invRole">
            <option value="ordinary">ordinary</option>
            <option value="super">super</option>
          </select>
          <div class="invite-create-help">ordinary can join. super can also create teams.</div>
        </div>
        <div class="invite-create-field">
          <label class="field-label" for="invUses">Max uses</label>
          <input id="invUses" type="number" min="1" value="1" />
          <div class="invite-create-help">How many accounts can register with this code.</div>
        </div>
        <div class="invite-create-field">
          <label class="field-label" for="invExp">Hours valid</label>
          <input id="invExp" type="number" min="1" value="24" placeholder="Blank = never expires" />
          <div class="invite-create-help">Leave blank so the invite never expires. Default is 24 hours.</div>
        </div>
        <button class="primary invite-create-submit" data-ui-click="[&quot;adminCreateInvite&quot;]">Create Invite</button>
      </div>
      <div class="muted u-8d2c7096">Owner invites can only be created via the server CLI for security.</div>
      ${newCode ? `
        <div class="invite-card u-mb-10">
          <div class="row-wrap u-row-between">
            <div>
              <b>New Invite Code (shown ONCE — server never stores plaintext):</b><br/>
              <code class="mono u-ddb0ba21">${esc(newCode.invite_code)}</code>
              <span class="pill ok u-391ef124">${esc(newCode.target_role)}</span>
              <span class="muted u-d005d945">${newCode.remaining_uses} use(s)</span>
            </div>
            <div class="row">
              <button class="sm primary" data-ui-click="[&quot;uiCopy&quot;,&quot;${esc(newCode.invite_code)}&quot;,&quot;Copied invite code&quot;]">Copy Code</button>
              <button class="sm" data-ui-click="[&quot;uiClearLastInvite&quot;]">Dismiss</button>
            </div>
          </div>
        </div>` : ''}
      <table>
        <thead><tr><th>Invite ID</th><th>Role</th><th>Remaining Uses</th><th>Expires</th><th>Status</th><th>Created</th><th>Actions</th></tr></thead>
        <tbody>
          ${invites.map(inv => {
            const expired = inv.expires_at_ms && now > inv.expires_at_ms;
            const exhausted = inv.remaining_uses <= 0;
            const status = inv.disabled ? 'disabled' : (expired ? 'expired' : (exhausted ? 'exhausted' : 'active'));
            const stCls = status === 'active' ? 'ok' : (status === 'disabled' ? 'danger' : 'warn');
            return `
              <tr>
                <td class="mono">${esc(inv.invite_id.slice(0, 12))}...</td>
                <td><span class="tag">${esc(inv.target_role)}</span></td>
                <td class="mono">${inv.remaining_uses}</td>
                <td class="mono">${inv.expires_at_ms ? new Date(inv.expires_at_ms).toLocaleString() : 'Never'}</td>
                <td><span class="pill ${stCls}">${status}</span></td>
                <td class="mono">${new Date(inv.created_at_ms).toISOString()}</td>
                <td>
                  ${status === 'active' ? `<button class="sm" data-ui-click="[&quot;adminDisableInvite&quot;,&quot;${esc(inv.invite_id)}&quot;]">Disable</button>` : ''}
                  <button class="sm danger" data-ui-click="[&quot;adminDeleteInvite&quot;,&quot;${esc(inv.invite_id)}&quot;]">Delete</button>
                </td>
              </tr>`;
          }).join('') || '<tr><td colspan="7" class="muted">No invites created yet.</td></tr>'}
        </tbody>
      </table>
    </div>
    <div class="card">
      <h4>Owner Admin — Users (Zero-Knowledge Metadata Only)</h4>
      <table>
        <thead><tr><th>UserID</th><th>Role</th><th>Bytes Used</th><th>Created</th><th>Actions</th></tr></thead>
        <tbody>
          ${users.map(u => `
            <tr>
              <td class="mono">${esc(u.user_id)}</td>
              <td><select data-ui-change="[&quot;adminSetRole&quot;,&quot;${esc(u.user_id)}&quot;,&quot;$value&quot;]" class="u-w-120">${['ordinary', 'super', 'owner'].map(r => `<option value="${r}" ${r === u.server_role ? 'selected' : ''}>${r}</option>`).join('')}</select></td>
              <td class="mono">${u.bytes_used}</td>
              <td class="mono">${new Date(u.created_at_ms).toISOString()}</td>
              <td>${u.user_id !== state.me.user_id ? `<button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Delete User&quot;,&quot;Delete user ${esc(u.user_id)} on server?&quot;,&quot;Delete User&quot;,&quot;adminDeleteUser&quot;,&quot;${esc(u.user_id)}&quot;]">Delete</button>` : '<span class="muted">(you)</span>'}</td>
            </tr>`).join('')}
        </tbody>
      </table>
    </div>
    <div class="card">
      <h4>Owner Admin — Teams (Zero-Knowledge Metadata Only)</h4>
      <table>
        <thead><tr><th>TeamID</th><th>Epoch</th><th>Members</th><th>Bytes Used</th><th>Created</th><th>Actions</th></tr></thead>
        <tbody>
          ${teams.map(t => `
            <tr>
              <td class="mono">${esc(t.team_id)}</td><td>${t.current_epoch}</td><td>${t.member_count}</td>
              <td class="mono">${t.bytes_used}</td><td class="mono">${new Date(t.created_at_ms).toISOString()}</td>
              <td><button class="sm danger" data-ui-click="[&quot;uiConfirm&quot;,&quot;Delete Team&quot;,&quot;Delete team ${esc(t.team_id)} on server?&quot;,&quot;Delete Team&quot;,&quot;adminDeleteTeam&quot;,&quot;${esc(t.team_id)}&quot;]">Delete</button></td>
            </tr>`).join('')}
        </tbody>
      </table>
    </div>`;
}
async function adminCreateInvite() {
  const target_role = document.getElementById('invRole').value;
  const uses = Math.max(1, parseInt(document.getElementById('invUses').value, 10) || 1);
  const expRaw = document.getElementById('invExp').value.trim();
  const expires_hours = expRaw ? Math.max(1, parseInt(expRaw, 10) || 24) : null;
  try {
    const res = await api('/api/admin/invites', {
      method: 'POST', body: JSON.stringify({ target_role, uses, expires_hours })
    });
    window._lastCreatedInvite = res;
    render();
    toast('Invite created');
  } catch (e) { toast(e.message, true); }
}
async function adminDisableInvite(id) {
  try {
    await api(`/api/admin/invites/${encodeURIComponent(id)}`, { method: 'DELETE' });
    toast('Invite disabled');
    render();
  } catch (e) { toast(e.message, true); }
}
function adminDeleteInvite(id) {
  openConfirmModal('Delete invite?', `Permanently delete invite ${id}? Any remaining uses will be lost. Existing accounts are unaffected.`,
    'Delete invite', () => deleteInviteRecords('by-id/'+encodeURIComponent(id), 'Invite deleted'));
}
function adminDeleteExpiredInvites() {
  openConfirmModal('Delete expired invites?', 'Permanently delete all invites that have expired according to this server’s clock? Invites without an expiration date will be kept.',
    'Delete expired invites', () => deleteInviteRecords('bulk/expired', 'Expired invites cleared'));
}
async function deleteInviteRecords(path, message) {
  try {
    await api('/api/admin/invites/'+path, { method:'DELETE' });
    toast(message);
    if (state.tab === 'admin') await render();
  } catch (e) { toast(e.message, true); }
}
async function adminSetRole(uid, new_role) { await api('/api/admin/role', { method: 'POST', body: JSON.stringify({ target_user_id: uid, new_role }) }); toast(`Updated role to ${new_role}`); render(); }
async function adminDeleteUser(uid) { await api(`/api/admin/user/${encodeURIComponent(uid)}`, { method: 'DELETE' }); toast('User deleted'); render(); }
async function adminDeleteTeam(tid) { await api(`/api/admin/team/${encodeURIComponent(tid)}`, { method: 'DELETE' }); toast('Team deleted'); await refreshSpaces(); render(); }



const profileCache = new Map();
const directUrl = uid => '/api/direct?peer=' + encodeURIComponent(uid);
const directPost = data => api('/api/direct', { method:'POST', body:JSON.stringify(data) });
const acceptedPeers = () => state.contacts.filter(c => c.accepted && c.user_id !== state.me.user_id).map(c => c.user_id);

async function profileFor(uid) {
  const old = profileCache.get(uid);
  if (old && Date.now() - old.at < 60000) return old.value;
  const value = api(directUrl(uid) + '&profile=true').then(rows => rows[0] || {name:'', text:''});
  profileCache.set(uid, {at:Date.now(), value});
  try { return await value; } catch (e) { profileCache.delete(uid); throw e; }
}

const avatarImages = new WeakMap();
async function paintProfile(node, profile) {
  const revision = node.profileRevision = (node.profileRevision||0)+1;
  node.title = profile.text;
  if (!node.dataset.initial) node.dataset.initial = node.textContent || '●';
  if (!profile.name.startsWith('data:image/jpeg;base64,')) {
    node.textContent = node.dataset.initial;
    return;
  }
  if (!avatarImages.has(profile)) {
    const bytes = Uint8Array.from(atob(profile.name.split(',')[1]), c => c.charCodeAt(0));
    avatarImages.set(profile,createImageBitmap(new Blob([bytes], {type:'image/jpeg'}), {resizeWidth:96,resizeHeight:96}));
  }
  const img = await avatarImages.get(profile);
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 96;
  canvas.getContext('2d').drawImage(img,0,0,96,96);
  if (revision===node.profileRevision) node.replaceChildren(canvas);
}

async function hydrateProfiles(el, cachedOnly = false) {
  if (!state.me) return;
  const allowed = new Set([state.me.user_id, ...acceptedPeers(), ...directHeads.keys()]);
  const status = document.getElementById('dmStatus');
  if (state.dm && status && !cachedOnly) {
    const peer = state.dm;
    profileFor(peer).then(p=>{ if (status.isConnected && state.dm===peer) status.textContent=p.text; }).catch(()=>{});
  }
  const avatars = [...el.querySelectorAll('[data-profile]'), document.getElementById('myAvatar')];
  if (!cachedOnly) {
    const ids = [...new Set(avatars.map(node=>node.dataset.profile || state.me.user_id))]
      .filter(uid=>allowed.has(uid) && !(Date.now()-profileCache.get(uid)?.at < 60000));
    for (let i=0; i<ids.length; i+=64) {
      const batch = ids.slice(i,i+64);
      if (batch.length===1) continue;
      const rows = api('/api/direct/profiles',{method:'POST',body:JSON.stringify(batch)})
        .then(list=>new Map(list.map(row=>[row.sender,row])));
      for (const uid of batch) {
        const entry = {at:Date.now()};
        entry.value = rows.then(map=>map.get(uid) || {text:'',name:''}).catch(()=>{
          if (profileCache.get(uid)===entry) profileCache.delete(uid);
          return {text:'',name:''};
        });
        profileCache.set(uid,entry);
      }
    }
  }
  for (const avatar of avatars) {
    const uid = avatar.dataset.profile || state.me.user_id;
    if (!allowed.has(uid) || !avatar.isConnected) continue;
    if (cachedOnly && !profileCache.has(uid)) continue;
    try { await paintProfile(avatar, await (cachedOnly ? profileCache.get(uid).value : profileFor(uid))); } catch { /* keep initials */ }
  }
}

document.getElementById('editProfile').onclick = async () => {
  try {
    const self = state.me.user_id;
    profileCache.delete(self);
    const current = await profileFor(self);
    let name = current.name;
    closeNav();
    openModal(`<h3>Edit profile</h3><span id="previewFace" class="msg-avatar profile-preview">●</span>
      <input id="photo" type="file" accept="image/jpeg,image/png,image/webp">
      <button id="clearFace">Remove picture</button>
      <p><label>Status <input id="statusText" maxlength="120" value="${esc(current.text)}" placeholder="Available, away, or a short note"></label></p>
      <p class="muted">Encrypted for your devices and current accepted contacts. Save again to share with new contacts.</p>
      <button class="primary" id="saveProfile">Save &amp; share</button> <button id="cancelProfile">Cancel</button>`);
    const face = document.getElementById('previewFace');
    document.getElementById('cancelProfile').onclick = closeModal;
    document.getElementById('clearFace').onclick = () => { name = ''; face.textContent = '●'; };
    const save = document.getElementById('saveProfile');
    document.getElementById('photo').onchange = async e => {
      const file = e.target.files[0];
      if (!file) return;
      save.disabled = true;
      try {
        const image = await createImageBitmap(file);
        const canvas = document.createElement('canvas');
        canvas.width = canvas.height = 96;
        const s = Math.min(image.width,image.height);
        canvas.getContext('2d').drawImage(image,(image.width-s)/2,(image.height-s)/2,s,s,0,0,96,96);
        image.close();
        name = canvas.toDataURL('image/jpeg',0.82);
        face.replaceChildren(canvas);
      } catch { toast('Could not open picture', true); } finally { save.disabled = false; }
    };
    save.onclick = async () => {
      save.disabled = true;
      const text = document.getElementById('statusText').value;
      const failed = [];
      for (const peer of [self,...acceptedPeers()]) {
        try { await directPost({profile:true,peer,text,name}); }
        catch { failed.push(resolveName(peer)); }
      }
      profileCache.delete(self);
      hydrateProfiles(document);
      if (!failed.length) closeModal();
      else toast('Unable to update ' + failed.join(', '),true);
      save.disabled = false;
      render();
    };
    await paintProfile(face,current);
  } catch(e) { toast(e.message,true); }
};

// Keep direct drafts, files and history out of team and personal space APIs.
const directHeads = new Map();
const directHistory = new Map();
const directDrafts = new Map();
const readKey = peer => accountBase+'dm.read.' + state.me.user_id + '.' + peer;
const directChannel = peer => 'dm-' + peer;
let chatVersion = 0;

function chooseDirect(peer) {
  peer = peer || null;
  if ((state.dm || null) === peer) return;
  directDrafts.set(state.dm || '', {text:state.chatDraft,files:state.chatAttachments});
  state.dm = peer;
  const draft = directDrafts.get(peer || '');
  state.chatDraft = draft?.text || '';
  state.chatAttachments = draft?.files || [];
  state.activeThreadId = state.editingMsgId = null;
  state.threadDraft = state.chatQuery = '';
  state.threadAttachments = [];
  state.threadAlsoChannel = false;
  hideRefAc();
  document.getElementById('emojiPickerPopup')?.remove();
  document.getElementById('content').replaceChildren();
}

function openDirect(peer) {
  chooseDirect(peer);
  state.tab = 'chat';
  render();
}

function directList() {
  const peers = new Set([...directHeads.keys(), ...acceptedPeers()]);
  if (state.dm) peers.add(state.dm);
  return [...peers].map(peer => {
    const unread = (directHeads.get(peer)?.incoming || 0) > Number(localStorage.getItem(readKey(peer)) || 0)
      || state.chatNotifications.some(n => n.unread && n.direct_peer===peer);
    return `<button class="nav-btn dm-row ${peer===state.dm?'active':''} ${unread?'dm-unread':''}"
      data-ui-click="[&quot;openDirect&quot;,&quot;${esc(peer)}&quot;]" title="${esc(peer)}">
      <span class="msg-avatar" data-profile="${esc(peer)}">${esc(resolveName(peer)[0])}</span>
      <span class="u-ellipsis">${esc(resolveName(peer))}</span>${unread?'<span class="notif-count" aria-label="Unread">●</span>':''}</button>`;
  }).join('') || '<p class="muted">Accept a contact to start a conversation.</p>';
}

function refreshDirectList(cachedOnly = false) {
  const list = document.getElementById('directList');
  if (list) { list.innerHTML = directList(); hydrateProfiles(list, cachedOnly); }
}

let directReady = false;
let directGeneration = 0;
async function syncDirectHeads() {
  const generation = ++directGeneration;
  directReady = false;
  const rows = await api('/api/direct/peers');
  if (generation!==directGeneration) return;
  directReady = true;
  for (const [peer,last,incoming] of rows) {
    if (!/^u1[a-z0-9]+$/.test(peer)) continue;
    if ((directHeads.get(peer)?.last || 0) <= last) directHeads.set(peer,{last,incoming});
  }
  refreshDirectList();
}

function readDirectThrough(peer,id) {
  if (document.hidden || state.tab !== 'chat' || state.dm !== peer || state.chatQuery) return;
  const key = readKey(peer);
  localStorage.setItem(key, String(Math.max(Number(localStorage.getItem(key)||0),id)));
  markChannelNotifsRead(state.me.user_id,directChannel(peer),state.activeThreadId);
}

// Fold only verified envelopes. A peer may never edit or delete another author's message.
function applyDirectRow(history, peer, row) {
  const messages = history.messages;
  history.after = row.id;
  const a = row.action;
  if (!a || a.kind === 'reply') {
    messages.set(row.id,{message_id:'dm-'+row.id,author_id:row.sender,body_md:row.text,pending:row.pending,
      channel_id:directChannel(peer),timestamp_ms:row.timestamp,reactions:[],
      reply_to:a ? 'dm-'+a.target : null,also_in_channel:!!a?.also,
      attachment:row.name ? {name:row.name,url:accountBase+directUrl(peer)+'&attachment='+row.id} : null});
    return;
  }
  const m = messages.get(a.target);
  if (!m) return;
  if (row.pending) m.pending = true;
  if (a.kind === 'react') {
    const users = new Set(m.reactions.find(([emoji])=>emoji===a.emoji)?.[1] || []);
    if (a.added) users.add(row.sender); else users.delete(row.sender);
    m.reactions = m.reactions.filter(([emoji])=>emoji!==a.emoji);
    if (users.size) m.reactions.push([a.emoji,[...users]]);
  } else if (a.kind === 'pin') m.pinned = a.pinned;
  else if (row.sender === m.author_id) {
    if (a.kind === 'edit') { m.body_md = row.text; m.edited = true; }
    if (a.kind === 'delete') messages.delete(a.target);
  }
}

// A page and a live delivery can overlap. Only a page or a matching
// per-conversation predecessor may advance the local cursor.
function historyFor(peer) {
  if (!directHistory.has(peer)) directHistory.set(peer,{
    messages:new Map(), after:0, wanted:0, cached:new Map(), revision:0
  });
  return directHistory.get(peer);
}

// Cached pages can have gaps and temporary IDs. Fold them onto a copy without
// moving the verified cursor or applying pending actions twice to live state.
function directView(peer) {
  const h = historyFor(peer);
  const extra = [...h.cached.values()].filter(row => row.id > h.after);
  if (!extra.length) return [...h.messages.values()];
  const view = {messages:structuredClone(h.messages)};
  for (const row of extra.sort((a,b)=>a.id-b.id)) applyDirectRow(view,peer,row);
  return [...view.messages.values()];
}

async function refreshDirectHistory(peer) {
  const h = historyFor(peer);
  const revision = ++h.revision;
  // The channel list and composer are already usable. Nothing here holds up
  // navigation, even if the server never finishes a history request.
  try {
    const rows = await api(directUrl(peer)+'&local=true');
    if (revision !== h.revision) return;
    h.cached = new Map(rows.filter(r=>r.id>h.after).map(r=>[r.id,r]));
    if (h.cached.size) await refreshChatView(peer);
  } catch (e) {
    if (state.dm===peer) toast('Could not load saved messages: '+e.message,true);
  }
  if (state.dm !== peer || state.tab !== 'chat') return;
  const before = h.after;
  try {
    await loadDirect(peer);
    if (h.after !== before) await refreshChatView(peer);
  } catch {
    directReady = false;
    const label = document.getElementById('dmStatus');
    if (label && state.dm===peer) label.textContent = 'Showing locally saved messages';
  }
}

async function loadDirect(peer) {
  const h = historyFor(peer);
  const last = directHeads.get(peer)?.last;
  if (!h.loading && directReady && last !== undefined && h.after >= Math.max(last,h.wanted))
    return [...h.messages.values()];
  if (!h.loading) {
    h.loading = (async()=>{
      for (;;) {
        const before = h.after;
        const rows = await api(directUrl(peer)+'&remote=true&after='+before);
        for (const row of rows) {
          if (row.id <= h.after) throw Error('Invalid direct message order');
          applyDirectRow(h,peer,row);
        }
        if (h.after >= h.wanted && (rows.length < 32 ||
            (directReady && h.after === directHeads.get(peer)?.last))) break;
        if (h.after === before) throw Error('Incomplete direct history');
      }
    })().finally(()=>{ h.loading = null; });
  }
  await h.loading;
  return [...h.messages.values()];
}

async function refreshChatView(peer) {
  if (state.tab !== 'chat' || state.dm !== peer) return;
  const el = document.getElementById('content');
  const active = document.activeElement;
  const focused = active && el.contains(active) && active.tagName.match(/^(INPUT|TEXTAREA)$/);
  const cursor = focused && [active.id, active.value, active.selectionStart, active.selectionEnd];
  const list = document.getElementById('chatMsgList');
  const savedScroll = list && list.scrollHeight-list.scrollTop-list.clientHeight > 60 ? list.scrollTop : null;
  await renderChat(el,true);
  if (state.dm !== peer || state.tab !== 'chat') return;
  if (cursor && cursor[0]) {
    const input = document.getElementById(cursor[0]);
    if (input && input.type !== 'file') {
      input.value = cursor[1];
      input.focus({preventScroll:true});
      input.setSelectionRange(cursor[2],cursor[3]);
    }
  }
  if (savedScroll !== null) document.getElementById('chatMsgList').scrollTop = savedScroll;
  hydrateProfiles(el,true);
}

async function acceptDirect(peer, {previous,row}) {
  if (row.pending) {
    const h = historyFor(peer);
    ++h.revision;
    h.cached.set(row.id,row);
    return refreshChatView(peer);
  }
  const head = directHeads.get(peer);
  const incoming = row.sender !== state.me.user_id;
  directHeads.set(peer, {
    last:Math.max(row.id,head?.last || 0),
    incoming:Math.max(incoming ? row.id : 0,head?.incoming || 0),
  });
  const h = directHistory.get(peer);
  const visible = state.tab === 'chat' && state.dm === peer;
  if (!h || !visible) {
    // Unopened conversations load history on demand, never on notification.
    if (h && !h.loading && previous === h.after) applyDirectRow(h,peer,row);
    refreshDirectList(true);
    return;
  }
  if (row.id <= h.after) return; // HTTP receipt and push can arrive in either order.
  if (h.loading || previous !== h.after) {
    h.wanted = Math.max(h.wanted,row.id);
    await loadDirect(peer);
    await refreshChatView(peer);
    return;
  }
  applyDirectRow(h,peer,row);
  if (row.action?.kind === 'react') {
    const m = h.messages.get(row.action.target);
    if (m) {
      for (const prefix of ['msg-','tmsg-']) {
        const strip = document.getElementById(prefix+m.message_id)?.querySelector('.react-row');
        if (strip) strip.innerHTML = reactionButtons(m);
      }
    }
    readDirectThrough(peer,h.after);
    if (document.hidden || state.chatQuery) refreshDirectList(true);
    return;
  }
  await refreshChatView(peer);
}

async function directAction(msgId, action, text='') {
  const peer = state.dm;
  if (!peer || !window._chatMsgsMap?.has(msgId)) return;
  const result = await directPost({peer,profile:false,text,name:'',receipt:true,
    action:{...action,target:Number(msgId.slice(3))}});
  const editing = state.dm === peer && state.editingMsgId === msgId;
  if (editing) state.editingMsgId = null;
  await acceptDirect(peer,result);
  if (editing) await refreshChatView(peer);
}

async function sendDirectChat(thread) {
  const peer = state.dm;
  const input = document.getElementById(thread?'threadIn':'chatIn');
  if (!input || input.disabled) return;
  const text = input.value.trim(), file = (thread?state.threadAttachments:state.chatAttachments)[0]?.file;
  if (!text && !file) return;
  const action = thread ? {kind:'reply',target:Number(state.activeThreadId.slice(3)),also:state.threadAlsoChannel} : null;
  input.disabled = true;
  try {
    const metadata = {peer,profile:false,text,name:file?.name || '',action,receipt:true};
    let result;
    if (file) {
      const header = new TextEncoder().encode(JSON.stringify(metadata));
      const size = new DataView(new ArrayBuffer(4));
      size.setUint32(0,header.byteLength);
      result = await api('/api/direct',{method:'POST',headers:{'Content-Type':'application/octet-stream'},
        body:new Blob([size,header,file])});
    } else result = await directPost(metadata);
    if (state.dm !== peer) {
      if (!thread) directDrafts.delete(peer);
      return acceptDirect(peer,result);
    }
    if (thread) { state.threadAttachments=[]; state.threadDraft=''; state.threadAlsoChannel=false; }
    else { state.chatAttachments=[]; state.chatDraft=''; }
    const box = document.getElementById(thread?'threadIn':'chatIn');
    if (box) {
      box.value = '';
      box.closest('.chat-composer')?.querySelector('.attach-chips')?.remove();
    }
    await acceptDirect(peer,result);
    if (state.dm === peer) document.getElementById(thread?'threadIn':'chatIn')?.focus();
  } catch(e) { toast(e.message,true); }
  finally { input.disabled = false; }
}

document.addEventListener('visibilitychange',()=>{
  if (!document.hidden && state.me) {
    if (!directReady) syncDirectHeads().catch(()=>{});
  }
});

async function generatePairQr() {
  const send = data => api('/api/devices/pair/qr',{method:'POST',body:JSON.stringify(data)});
  openModal('<h3>Pair device</h3><div id="qrRoom">Creating code…</div><button data-ui-click="[&quot;closeModal&quot;]">Close</button>');
  const room = document.getElementById('qrRoom');
  const active = () => room.isConnected && !document.getElementById('modalBackdrop').classList.contains('hidden');
  try {
    const {token,size,cells} = await send({op:'create'});
    if (!active()) return;
    const canvas = document.createElement('canvas');
    canvas.className = 'pair-qr';
    canvas.width = canvas.height = (size+8)*6;
    const ctx = canvas.getContext('2d');
    ctx.fillStyle = '#fff';
    ctx.fillRect(0,0,canvas.width,canvas.height);
    ctx.fillStyle = '#000';
    cells.forEach((black,i) => { if (black) ctx.fillRect((4+i%size)*6,(4+Math.floor(i/size))*6,6,6); });
    room.textContent = 'On your new device, choose Pair Device → Join by QR image. Valid for 3 minutes.';
    room.append(canvas);
    const download = document.createElement('a');
    download.href = canvas.toDataURL();
    download.download = 'encollab-pair.png';
    download.textContent = 'Save QR image';
    room.append(download);
    while (active()) {
      await new Promise(r => setTimeout(r,2000));
      if (!active()) return;
      const {sas,request} = await send({op:'peek',token});
      if (!request || !active()) continue;
      room.innerHTML = `<h2 class="mono">${esc(sas)}</h2><p>Only approve if the same code appears on your new device. Approval grants access to your account.</p>
        <button id="qrApprove" class="primary">Codes match · Approve device</button>`;
      document.getElementById('qrApprove').onclick = async e => {
        e.target.disabled = true;
        try {
          const result = await send({op:'approve',token,request});
          if (result.manual) {
            room.textContent = 'Device authorized, but delivery failed. Paste this sealed approval into the manual pairing field on the new device.';
            const box = document.createElement('textarea');
            box.readOnly = true;
            box.value = result.manual;
            room.append(box);
          } else room.textContent = 'Approved. Finish setup on your new device.';
          render();
        } catch(err) { room.textContent = err.message; }
      };
      return;
    }
  } catch(e) { room.textContent = e.message; }
}

// Account navigation uses full page transitions so a previous account's
// in-flight requests, caches, editor state and socket never change identity.
let accounts = [];
let directoryRevision = 0;
const accountHeaders = {'X-Encollab-Accounts':'1','Content-Type':'application/json'};
const accountLabel = a => a.unlocked ? a.name+' · '+a.server :
  (a.base ? 'Account '+a.base.slice(3,9) : 'Original account')+(a.pending?' · Finish setup':' · Locked');
const accountSpaces = a => [{team_id:a.user,name:'Personal'}, ...a.teams];
const accountSpaceLabel = (a,id) => accountSpaces(a).find(t=>t.team_id===id)?.name || id;
const activityLabels = {chat_message:'Message',calendar_reminder:'Calendar reminder',issue_due:'Issue due',
  alert:'Security alert',inbox:'Inbox',team_revoked:'Team access revoked'};

function confirmLeaveWorkspace() {
  if ((state.chatDraft || state.threadDraft || state.editingMsgId || state.chatAttachments.length || state.threadAttachments.length ||
      document.getElementById('chatIn')?.value) && !confirm('Leave this view and discard the unsent message?')) return false;
  return !state.call.active || confirm('Leave this call to switch views?');
}

async function visitAccount(base, route='/') {
  if (!confirmLeaveWorkspace()) return;
  closeModal();
  if (!(await flushPendingDocSave())) return;
  if (base===accountBase && route.startsWith('/#/')) {
    closeNav();
    return handleHashNav(route.slice(1));
  }
  location.assign(base+route);
}

async function accountAction(action,base) {
  const response = await fetch('/_accounts',{method:'POST',headers:accountHeaders,
    body:JSON.stringify({action,base})});
  if (!response.ok) throw Error('Account action failed ('+response.status+')');
  if (action==='add') return (await response.json()).base;
}

async function addLocalAccount() {
  if (!(await flushPendingDocSave())) return;
  try { await visitAccount(await accountAction('add')); }
  catch(e) { toast(e.message,true); }
}

function unlockedAccounts() {
  if (accounts.length) return accounts.filter(a=>a.unlocked);
  return [{base:accountBase, user:state.me.user_id, name:state.me.display_name,
    server:location.host, teams:state.teams, unlocked:true, recent:[],
    connected:null, server_version:null, server_version_state:'checking'}];
}

function accountLinkState(a) {
  if (a?.connected===true) return 'connected';
  if (a?.connected===false) return 'offline';
  return 'checking';
}

function accountLinkLabel(state) {
  return state==='connected' ? 'Connected' : state==='offline' ? 'Offline' : '...';
}

function accountVersionLabel(a) {
  if (a.server_version_state==='known' && a.server_version) return 'v'+a.server_version;
  if (a.server_version_state==='unknown') return 'unknown';
  if (a.server_version_state==='unavailable') return 'unavailable';
  if (typeof a.server_version==='string' && a.server_version) return 'v'+a.server_version;
  return a.connected===false ? 'unavailable' : 'Connecting';
}

function accountVersionProblem(a, unlocked) {
  const label = accountVersionLabel(a);
  if (label==='unknown' || label==='unavailable') return true;
  if (label==='Checking' || !a.server_version) return false;
  return unlocked.some(other => other.base!==a.base && other.server_version && other.server_version!==a.server_version);
}

function accountStatusText(a) {
  const server = a.server.replace(/^https:\/\//,'');
  return `${server} · ${accountVersionLabel(a)} · ${accountLinkLabel(accountLinkState(a))}`;
}

function drawAccountLink(a) {
  const mark = document.getElementById('accountLink');
  if (!mark) return;
  const state = accountLinkState(a);
  mark.dataset.state = state;
  mark.textContent = accountLinkLabel(state);
}

async function selectWorkspace(base, id) {
  const routes = {issues:'issues', files:'folder', git:'git', chat:'chat/general'};
  const tab = routes[state.tab] ? state.tab : 'chat';
  if (base!==accountBase) return visitAccount(base,'/#/'+encodeURIComponent(id)+'/'+routes[tab]);
  if (id===state.space) return switchTab(tab);
  if (!confirmLeaveWorkspace() || !(await flushPendingDocSave())) return;
  closeNav();
  state.tab = tab;
  chooseDirect(null);
  state.chatDraft = state.chatQuery = '';
  state.chatAttachments = [];
  state.editingMsgId = null;
  directDrafts.delete('');
  state.space = id;
  state.channel = 'general';
  state.activeThreadId = null;
  state.threadDraft = '';
  state.threadAttachments = [];
  state.threadAlsoChannel = false;
  state.activeIssueId = null;
  state.activeIssueKey = null;
  state.selectedIssues.clear();
  loadIssuePrefs();
  state.activeFolder = '';
  stopDocPresence();
  state.activeFile = null;
  state.docSavePending = null;
  state.docDirty = false;
  state.sheetMeta = null;
  state.activeRepo = null;
  await render();
}

function drawAccounts() {
  const list = document.getElementById('accountList');
  list.replaceChildren();
  let unread = 0;
  const rows = accounts.length ? accounts : unlockedAccounts();
  const unlocked = rows.filter(a=>a.unlocked);
  const quiet = unlocked.length && unlocked.every(a=>a.connected===true && !accountVersionProblem(a, unlocked));
  for (const a of rows) {
    if (!a.unlocked) {
      const unlock = document.createElement('button');
      unlock.className = 'account-item';
      unlock.textContent = accountLabel(a);
      unlock.onclick = () => visitAccount(a.base);
      list.append(unlock);
      continue;
    }
    const current = a.base===accountBase;
    const count = current ? 0 : a.recent.filter(item=>
      item.time > Number(localStorage.getItem('activity.seen'+a.base)||0)).length;
    unread += count;
    const group = document.createElement('details');
    group.className = 'workspace-group';
    const preference = 'encollab.folded'+a.base;
    group.open = localStorage.getItem(preference)!=='1';
    group.ontoggle = () => {
      if (!group.isConnected) return;
      if (group.open) localStorage.removeItem(preference);
      else localStorage.setItem(preference,'1');
    };
    const summary = document.createElement('summary');
    const link = accountLinkState(a);
    const statusClass = link==='offline' ? 'account-offline' : link==='checking' ? 'account-checking' :
      accountVersionProblem(a, unlocked) ? 'account-version' : '';
    summary.innerHTML = `<b>${esc(a.name)}${count ? ' ('+count+')' : ''}</b><small class="${statusClass}">${esc(accountStatusText(a))}</small>`;
    if (quiet) summary.querySelector('small').classList.add('muted');
    group.append(summary);
    for (const t of accountSpaces(a)) {
      const btn = document.createElement('button');
      btn.className = 'workspace-link';
      btn.dataset.account = a.base;
      btn.dataset.space = t.team_id;
      btn.title = accountLabel(a);
      btn.textContent = t.name || t.team_id;
      btn.onclick = () => selectWorkspace(a.base,t.team_id);
      group.append(btn);
    }
    list.append(group);
    if (current) {
      document.getElementById('accountName').textContent = a.name;
      document.title = accountLabel(a)+' · Encollab';
      document.getElementById('accountIndicator').textContent = accounts.length>1 ? accountLabel(a) : '';
      drawAccountLink(a);
    }
  }
  document.getElementById('otherUnread').textContent = unread ? '('+unread+')' : '';
  markWorkspace();
}

function markWorkspace() {
  const current = accounts.find(a=>a.base===accountBase);
  document.getElementById('workLabel').textContent = current ?
    current.name+' · '+accountSpaceLabel(current,state.space) : spaceLabel(state.space);
  for (const btn of document.querySelectorAll('.workspace-link')) {
    const selected = btn.dataset.account===accountBase && btn.dataset.space===state.space;
    btn.setAttribute('aria-current', selected?'true':'false');
  }
}

async function refreshAccounts() {
  const revision = ++directoryRevision;
  const response = await fetch('/_accounts',{headers:accountHeaders,cache:'no-store'});
  if (!response.ok) return false;
  const rows = await response.json();
  if (revision !== directoryRevision || !Array.isArray(rows) || !rows.length) return false;
  const current = rows.find(a=>a.base===accountBase);
  if (!current) { location.replace('/'); return false; }
  if (!current.unlocked || current.user!==state.me.user_id) { location.reload(); return false; }
  const changed = accounts.some(a=>a.unlocked && !rows.some(b=>b.base===a.base && b.unlocked && b.user===a.user));
  accounts = rows;
  if (changed) {
    window._calEventsMap?.clear();
    if (state.tab==='calendar') document.getElementById('content').replaceChildren();
  }
  const form = document.getElementById('ceSpace');
  if (form && (changed || !calendarSources().some(c=>c.key===form.value))) {
    const visible = !form.closest('.hidden');
    closeModal();
    document.getElementById('modalBody').replaceChildren();
    if (visible) toast('Available calendars changed. Reopen the event.',true);
  }
  if (state.tab==='calendar') render();
  localStorage.setItem('activity.seen'+accountBase,String(Date.now()));
  drawAccounts();

  const panel = document.getElementById('accountPanel');
  if (panel && !panel.closest('.hidden')) showAccountView(panel.dataset.view);
  return true;
}

function startAccountFeed() {
  const ws = new WebSocket((location.protocol==='https:'?'wss://':'ws://')+location.host+'/_accounts/ws');
  ws.onopen = () => refreshAccounts().catch(console.warn);
  ws.onclose = () => setTimeout(startAccountFeed,4000);
  ws.onmessage = ev => {
    const item = JSON.parse(ev.data);
    const account = accounts.find(a=>a.base===item.base);
    if (item.calendar) {
      // The selected account already streams this on its own UI socket.
      if (item.base!==accountBase && account?.unlocked && state.tab==='calendar')
        enqueueChange([item.space,item.calendar,item.base]);
      return;
    }
    if (item.refresh || !account?.unlocked) return refreshAccounts().catch(console.warn);
    if (account.recent.some(n=>n.id===item.id)) return;
    account.recent.unshift(item);
    account.recent.length = Math.min(30,account.recent.length);
    drawAccounts();
    if (document.getElementById('accountPanel')?.dataset.view==='Activity') showAccountView('Activity');
    if (item.base===accountBase || item.viewing) return;
    const label = activityLabels[item.kind]+' · '+accountSpaceLabel(account,item.space);
    if (localStorage.getItem(item.base+'encollab.osNotifications')!=='0')
      showOsNotification(accountLabel(account),label,'activity:'+item.id,()=>visitAccount(item.base,item.route),true);
    toast(account.name+' · '+label);
  };
}

async function pollAccountStatus() {
  const response = await fetch('/_accounts',{headers:accountHeaders,cache:'no-store'});
  if (!response.ok) return;
  const rows = await response.json();
  if (!Array.isArray(rows) || !rows.length || !accounts.length) return;
  let changed = false;
  for (const row of rows) {
    const current = accounts.find(a=>a.base===row.base);
    if (!current || current.unlocked!==row.unlocked) return refreshAccounts();
    if (!row.unlocked) continue;
    if (current.connected!==row.connected || current.server_version!==row.server_version
        || current.server_version_state!==row.server_version_state) {
      current.connected = row.connected;
      current.server_version = row.server_version;
      current.server_version_state = row.server_version_state;
      changed = true;
    }
  }
  if (changed) drawAccounts();
}

async function startAccounts() {
  if (!await refreshAccounts()) {
    drawAccounts();
    return;
  }
  document.getElementById('addAccount').onclick = addLocalAccount;
  document.getElementById('manageAccounts').onclick = () => switchTab('manage');
  window.addEventListener('storage',e=>{ if (e.key?.startsWith('activity.seen')) drawAccounts(); });
  window.addEventListener('pageshow',e=>{ if (e.persisted) location.reload(); });
  startAccountFeed();
  setInterval(() => pollAccountStatus().catch(console.warn), 3000);
}

function accountResult(parent, account, title, detail, route) {
  const button = document.createElement('button');
  button.className = 'account-item';
  button.innerHTML = `<b>${esc(title)}</b><small>${esc(accountLabel(account))} · ${esc(detail)}</small>`;
  button.onclick = () => visitAccount(account.base,route);
  parent.append(button);
}

function manageRow(panel, a) {
  const row = document.createElement('div');
  row.className = 'account-manage';
  const label = document.createElement('strong');
  label.textContent = accountLabel(a)+(a.base===accountBase?' (current)':'');
  row.append(label);
  const action = (title,fn)=>{
    const b = document.createElement('button');
    b.className='sm';
    b.textContent = title;
    b.onclick = async () => { try { await fn(); } catch(e) { toast(e.message,true); } };
    row.append(b);
  };
  if (a.base!==accountBase) action(a.unlocked?'Open':'Unlock',()=>visitAccount(a.base));
  if (a.unlocked) action('Lock',async ()=>{
    if (a.base===accountBase) return lockKeystore();
    if (!confirm('Lock '+accountLabel(a)+' in every window? Save any edits in its other windows first.')) return;
    const res = await fetch(a.base+'/setup/lock',{method:'POST'});
    if (!res.ok) throw Error('Could not lock account');
    await refreshAccounts();
  });
  if (a.base && !a.pending) action('Remove from list',async ()=>{
    if (!confirm('Remove '+accountLabel(a)+' from this device’s list? This closes its sessions. Files remain on disk and the server account is unchanged.')) return;
    if (a.base===accountBase && !(await flushPendingDocSave())) return;
    await accountAction('remove',a.base);
    if (a.base===accountBase) location.replace('/');
    else await refreshAccounts();
  });
  panel.append(row);
}

async function accountQuery(view,text) {
  const response = await fetch('/_accounts/query',{method:'POST',headers:accountHeaders,
    body:JSON.stringify({view,text})});
  if (!response.ok) throw Error('Could not load account data');
  return response.json();
}

async function showAccountView(view) {
  const panel = document.getElementById('accountPanel');
  if (!panel || panel.closest('.hidden')) return;
  const previousQuery = panel.querySelector('input')?.value;
  panel.dataset.view = view;
  const body = document.createElement('div');
  panel.replaceChildren(body);
  const online = unlockedAccounts();
  if (view==='Manage') {
    for (const a of accounts) manageRow(body,a);
    const add = document.createElement('button');
    add.textContent = '+ Add account';
    add.onclick = addLocalAccount;
    body.append(add);
    return;
  }
  if (view==='Activity') {
    const recent = online.flatMap(a=>a.recent.map(n=>({a,n}))).sort((x,y)=>y.n.time-x.n.time);
    if (!recent.length) body.textContent = 'No recent notifications from unlocked accounts.';
    for (const {a,n} of recent) accountResult(body,a,activityLabels[n.kind]+' · '+accountSpaceLabel(a,n.space),
      new Date(n.time).toLocaleString(),n.route);
    return;
  }
  body.innerHTML = `<form class="row"><input data-enter-custom="1" aria-label="Search accounts" placeholder="Channel messages, files, issues and PRs" required>
    <button>Search</button></form><p>Search local data from unlocked accounts.</p><div></div>`;
  const input = body.querySelector('input');
  input.value = previousQuery || '';
  input.focus();
  body.querySelector('form').onsubmit = async ev => {
    ev.preventDefault();
    const q = input.value.trim();
    if (!q) return;
    const results = document.createElement('div');
    body.lastElementChild.replaceWith(results);
    const status = body.querySelector('p');
    status.textContent = 'Searching…';
    let rows;
    try { rows = await accountQuery('search',q); }
    catch(e) { if (results.isConnected) status.textContent = e.message; return; }
    if (!results.isConnected) return;
    let failed = 0;
    for (const a of online) {
      if (!rows[a.base]) { failed++; continue; }
      for (const hit of rows[a.base]) {
        accountResult(results,a,hit.title,accountSpaceLabel(a,hit.space),
          '/#/'+encodeURIComponent(hit.space)+'/'+hit.kind+'/'+encodeURIComponent(hit.key));
      }
    }
    if (results.isConnected) status.textContent = results.childElementCount+' matches'+(failed?' · Some sources unavailable':'');
  };
}

init();

const storageBytes = n => n == null ? 'Unknown' : n >= 2**30 ? (n/2**30).toFixed(2)+' GiB' : formatTransferBytes(n);
function storageMetrics(rows) {
  return '<div class="storage-metrics">'+rows.map(([label,value])=>
    `<div><span class="muted">${esc(label)}</span><strong>${esc(storageBytes(value))}</strong></div>`).join('')+'</div>';
}

async function renderStorage(el, focusSpace) {
  const version = viewVersion;
  const data = await api('/api/storage');
  if (version !== viewVersion || state.tab !== 'storage') return;
  const total = key => data.spaces.reduce((n,s)=>n+s[key],0);
  const owner = state.me.server_role==='owner';
  const managed = data.spaces.filter(s=>s.manage);
  el.innerHTML = `<div id="storagePanel">
    <section class="card">
      <div class="row-wrap"><h4>On this device · ${esc(state.me.display_name)}</h4>
      <span class="pill ${data.pending?'warn':'ok'}">${data.pending?data.pending+' pending sync':'Up to date locally'}</span>
      <button class="sm" id="storageRefresh">Refresh</button></div>
      ${storageMetrics([['Account folder',data.directory],['SQLite database',data.database],['Reusable in database',data.reusable],['File cache',total('chunks')],['Git caches',total('git')],['Saved DMs',data.dm]])}
      <p class="muted">DMs and ${storageBytes(total('pending_bytes')+data.pending_dm)} of queued data are inside the database. Pending Git pushes stay in the Git cache.</p>
      <div class="row-wrap"><button id="clearDownloads">Clear unpinned downloads</button><button id="compactDb">Compact database</button></div>
    </section>
    <section class="card">
      <h4>Offline storage</h4>
      <form class="storage-settings" id="cacheSettings">
        <label>File cache (MiB)<input required type="number" min="0" max="1048576" name="cache_mib" value="${data.cache_mib}"></label>
        <label>Keep DMs locally (days)<input required type="number" min="0" max="36500" name="dm_days" value="${data.dm_days}"></label>
        <button class="primary">Save settings</button>
      </form>
      <p class="muted">Zero disables unpinned file caching or keeps DMs indefinitely. Pinned files can exceed the cache limit. Expired messages can be fetched again online.</p>
    </section>
    <section class="card"><h4>Files and repositories</h4>
      <p class="muted">Pin to keep a local copy. File sizes show the full document size. Repository sizes show local disk use.</p>
      <input id="storageSearch" type="search" placeholder="Filter by file or repository name" aria-label="Filter storage items">
      <div id="storageSpaces"></div>
    </section>
    ${managed.length?`<section class="card"><h4>Clean up server history</h4>
      <p>Remove encrypted chunks from deleted files and replaced versions. Only uploads identified as file chunks are eligible.</p>
      <form class="storage-settings" id="historyForm">
        <label>Space<select name="space">${managed.map(s=>`<option value="${esc(s.space)}" ${s.space===state.space?'selected':''}>${esc(s.label)}</option>`).join('')}</select></label>
        <label>Keep at least (days)<input type="number" name="days" required min="1" max="36500" value="30"></label>
        <button>Preview cleanup</button>
      </form>
      <p class="storage-history-option"><label><input type="checkbox" class="u-w-auto" form="historyForm" name="history"> Also erase deleted issue, channel message, calendar and live document content and remove old snapshots</label></p>
      <p class="muted">One-time cleanup for everyone in this space. Upgrade all clients before erasing history. Signed headers, file manifests and deletion markers remain. Backups and offline copies may still contain data.</p>
      <div id="historyResult" role="status"></div></section>`:''}
    ${owner?'<section class="card"><h4>Server storage</h4><div id="serverStorage"><button id="inspectDisk">Load server usage and quotas</button></div></section>':''}
  </div>`;
  const panel=el.querySelector('#storagePanel');
  const refresh = space => renderStorage(el,space).catch(e=>toast(e.message,true));
  const change = async body => {
    if (!panel.isConnected || panel.inert) return;
    panel.inert=true;
    try {
      await api('/api/storage',{method:'POST',body:JSON.stringify(body)});
      if (panel.isConnected) await refresh(body.space);
      toast('Storage updated');
    } catch(e) { toast(e.message,true); }
    finally { panel.inert=false; }
  };
  panel.querySelector('#storageRefresh').onclick=()=>refresh();
  panel.querySelector('#cacheSettings').onsubmit=e=>{
    e.preventDefault();
    const fields=new FormData(e.target);
    const action={op:'settings',cache_mib:Number(fields.get('cache_mib')),dm_days:Number(fields.get('dm_days'))};
    if (action.dm_days && (!data.dm_days || action.dm_days<data.dm_days))
      openConfirmModal('Shorten local retention?', 'Older cached DMs will be removed from this device. Conversations with pending sends are protected.', 'Save settings',()=>change(action));
    else change(action);
  };
  panel.querySelector('#clearDownloads').onclick=()=>openConfirmModal('Clear downloads?', 'Unpinned files will need to be downloaded again. Pending uploads are preserved.', 'Clear downloads',()=>change({op:'clear_downloads'}));
  panel.querySelector('#compactDb').onclick=()=>openConfirmModal('Compact the local database?', 'This can temporarily pause local writes and requires free disk space. Pending changes are preserved.', 'Compact',()=>change({op:'compact'}));
  const search=panel.querySelector('#storageSearch');
  function draw() {
    const q=search.value.toLowerCase();
    const list=panel.querySelector('#storageSpaces');
    list.replaceChildren();
    for (const s of data.spaces) {
      const items=s.items.filter(i=>i.name.toLowerCase().includes(q));
      if (q && !items.length) continue;
      const group=document.createElement('details');
      group.open=!!q || s.space===(focusSpace||state.space);
      group.innerHTML=`<summary>${esc(s.label)} <span class="muted"> · ${storageBytes(s.chunks)} cached · ${storageBytes(s.git)} Git · ${storageBytes(s.pending_bytes)} queued</span></summary>`;
      list.append(group);
      if (!items.length) group.append('No files or repositories');
      for (const item of items) {
        const row=document.createElement('div');
        row.className='storage-item';
        row.innerHTML=`<div><b>${esc(item.name)}</b><br><span class="muted">${item.kind==='git'?'Git':'File'} · ${storageBytes(item.bytes)}${item.pending?' · Pending push':''}${item.pinned?' · Pinned':''}</span></div>`;
        function action(op,label,confirm) {
          const btn=document.createElement('button');
          btn.className='sm';
          btn.type='button';
          btn.textContent=label;
          btn.disabled=item.pending && op!=='unpin';
          const run=()=>change({op,space:s.space,name:item.name,kind:item.kind});
          btn.onclick=()=>confirm ? openConfirmModal(label+'?',confirm,label,run) : run();
          row.append(btn);
        }
        if (item.pinned) action('unpin','Unpin');
        else action('pin','Pin offline');
        if (item.kind==='git') {
          if (!item.pinned) action('clear','Clear cache','The next checkout will need a server connection.');
          action('rebuild','Rebuild','Download a fresh local copy from the server. This may require extra space.');
        }
        group.append(row);
      }
    }
    if (!list.childElementCount) list.textContent='No matching files or repositories';
  }
  search.oninput=draw;
  draw();
  const form=panel.querySelector('#historyForm');
  if (form) form.onsubmit=async e=>{
    e.preventDefault();
    const base=accountBase;
    const fields=new FormData(form);
    const input={space:fields.get('space'),days:Number(fields.get('days')),history:fields.has('history')};
    const label=form.elements.space.selectedOptions[0].textContent;
    const result=panel.querySelector('#historyResult');
    async function run(confirmation) {
      if (!panel.isConnected || base!==accountBase || panel.inert) return;
      panel.inert=true;
      result.textContent=confirmation?'Rechecking and applying cleanup…':'Verifying signed history…';
      try {
        const p=await api('/api/storage/history',{method:'POST',body:JSON.stringify({...input,confirmation})},base);
        if (!panel.isConnected || base!==accountBase) return;
        const summary=`${label} · ${p.chunks} file chunks · ${p.snapshots} snapshots · ${p.events} event bodies · ${storageBytes(p.bytes+p.body_bytes)} logical data`;
        if (p.applied) {
          result.textContent='Cleanup completed. '+summary;
          return;
        }
        if (!p.chunks && !p.events && !p.snapshots) {
          result.textContent='No data eligible for cleanup in '+label+'.';
          return;
        }
        result.textContent=summary;
        openConfirmModal('Permanently remove this data?',summary+`
Minimum age is ${input.days} days. This affects everyone in ${label} and cannot be undone.`,
          'Remove permanently',()=>run(p.token));
      } catch(error) { result.textContent=error.message; }
      finally {panel.inert=false;}
    }
    await run();
  };
  if (owner) panel.querySelector('#inspectDisk').onclick=()=>serverStorage(panel.querySelector('#serverStorage'));
}

async function serverStorage(root) {
  const request = data => api('/api/admin/storage',{method:'POST',body:JSON.stringify(data)});
  root.textContent='Reading server storage…';
  try {
    const d=await request({op:'report'});
    if (!root.isConnected) return;
    const members=[];
    await Promise.all((state.teams||[]).map(async t=>{
      try { members.push(...await api('/api/spaces/'+encodeURIComponent(t.team_id)+'/members')); }
      catch {}
    }));
    if (!root.isConnected) return;
    root.innerHTML=`
      ${d.low_disk?'<div class="alert-banner">Free space is below the server warning threshold.</div>':''}
      ${storageMetrics([['Data directory',d.directory_bytes],['Free on disk',d.free_bytes],['Blob files',d.blob_files_bytes],['Database',d.database_bytes],['Managed Git packs',d.managed_git_bytes],['Snapshot blobs',d.snapshot_blob_bytes],['Encrypted events',d.encrypted_event_bytes],['Direct messages',d.dm_bytes],['Inbox',d.inbox_bytes]])}
      <p class="muted">Git and snapshots are included in blob storage. Events include channel messages. Older Git packs may be unclassified.</p>
      <form class="storage-settings"><label>Keep old Git packs (days)<input name="days" required type="number" min="1" max="36500" value="${d.git_grace_days}"></label>
      <label>Low disk warning (MiB)<input name="warn" required type="number" min="0" max="1073741824" value="${Math.ceil(d.warn_below_bytes/2**20)}"></label>
      <button>Save server policy</button></form>
      <p><button id="previewCleanup">Preview Git cleanup</button></p>
      <h4>Logical quotas</h4><p class="muted">Set a limit per user or team in MiB. Zero removes the limit. Lowering a limit blocks new storage without removing existing content.</p>
      <div id="quotaRows"></div>`;
    const save=async body=>{
      try {await request(body); toast('Server storage updated'); if(root.isConnected) await serverStorage(root);}
      catch(e){toast(e.message,true);}
    };
    root.querySelector('form').onsubmit=e=>{
      e.preventDefault();
      const form=new FormData(e.target);
      save({op:'policy',grace_days:Number(form.get('days')),warn_bytes:Number(form.get('warn'))*2**20});
    };
    root.querySelector('#previewCleanup').onclick=async()=>{
      try {
        const p=await request({op:'preview'});
        if (!p.eligible_packs) return toast('No Git packs eligible for cleanup');
        openConfirmModal('Collect unused Git packs?',`${p.eligible_packs} eligible packs · ${storageBytes(p.logical_bytes)} logical storage. Shared bytes may remain on disk. Eligibility is checked again when cleanup runs.`,'Collect packs',()=>save({op:'collect'}));
      } catch(e){toast(e.message,true);}
    };
    for (const row of d.spaces) {
      const form=document.createElement('form');
      form.className='storage-item';
      const name=knownQuotaName(row.space, members);
      form.innerHTML=`<div>${name?`<b>${esc(name)}</b><br><span class="mono muted">${esc(row.space)}</span>`:`<span class="mono">${esc(row.space)}</span>`}<br>${storageBytes(row.logical_bytes)} used · ${row.quota?storageBytes(row.quota):'Unlimited'}</div>
        <input name="quota" aria-label="Quota in MiB for ${esc(name||row.space)}" type="number" min="0" max="1073741824" required value="${Math.ceil((row.quota||0)/2**20)}">
        <button class="sm">Set quota</button>`;
      form.onsubmit=e=>{e.preventDefault(); save({op:'quota',space:row.space,bytes:Number(new FormData(form).get('quota'))*2**20});};
      root.querySelector('#quotaRows').append(form);
    }
  } catch(e){root.textContent='Server storage unavailable. '+e.message;}
}
