const setupBase = location.pathname.match(/^\/a\/[a-f0-9]{32}(?=\/)/)?.[0] || '';

async function accountChooser() {
  const headers = {'X-Encollab-Accounts':'1','Content-Type':'application/json'};
  const res = await fetch('/_accounts',{headers});
  if (!res.ok) return;
  const accounts = await res.json();
  if (!accounts.length) return;
  const area = document.getElementById('accountChooser');
  for (const a of accounts) {
    const button = document.createElement('button');
    button.textContent = a.unlocked ? a.name+' · '+a.server :
      (a.base ? 'Account '+a.base.slice(3,9) : 'Original account') + (a.pending ? ' · Finish setup' : ' · Locked');
    button.disabled = a.base === setupBase;
    button.onclick = () => location.assign(a.base+'/');
    area.append(button);
  }
  if (accounts.some(a=>a.base===setupBase)) {
    const add = document.createElement('button');
    add.textContent = '+ Add account';
    add.onclick = async () => {
      const r = await fetch('/_accounts',{method:'POST',headers,body:JSON.stringify({action:'add'})});
      if (r.ok) location.assign((await r.json()).base+'/');
      else document.getElementById('errBox').textContent = 'Could not create a new account directory.';
    };
    area.append(add);
  }
}

let mode = 'register';
let defaultSrv = '';

function bindFormActions() {
  const area = document.getElementById('formArea');
  area.querySelector('#unlockBtn')?.addEventListener('click', doUnlock);
  area.querySelector('#regBtn')?.addEventListener('click', doRegister);
  area.querySelector('#qrCamera')?.addEventListener('click', startQrCamera);
  area.querySelector('#qrImage')?.addEventListener('change', readPairQr);
  area.querySelector('#pairReqBtn')?.addEventListener('click', doPairRequest);
  area.querySelector('#pairDoneBtn')?.addEventListener('click', doPairComplete);
  area.querySelector('#recBtn')?.addEventListener('click', doRecover);
  area.querySelector('#copyPaperBtn')?.addEventListener('click', copyPaperKey);
  area.querySelector('#downloadPaperBtn')?.addEventListener('click', downloadPaperKey);
  area.querySelector('#printPaperBtn')?.addEventListener('click', () => window.print());
  area.querySelector('#paperContinue')?.addEventListener('click', ackPaperKey);
  area.querySelector('#paperSaved')?.addEventListener('change', (e) => {
    const btn = document.getElementById('paperContinue');
    if (btn) btn.disabled = !e.target.checked;
  });
  area.querySelector('#remUnlock')?.addEventListener('change', (e) => {
    const warn = document.getElementById('remWarn');
    if (warn) warn.style.display = e.target.checked ? 'block' : 'none';
  });
  area.querySelector('#pass')?.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') doUnlock();
  });
  area.onkeydown = (e) => {
    if (e.key !== 'Enter' || e.target.tagName !== 'INPUT' || e.target.type === 'checkbox') return;
    e.preventDefault();
    if (mode === 'register') doRegister();
    else if (mode === 'pair') {
      const s2 = document.getElementById('pairStep2');
      if (document.getElementById('pairReqBtn').disabled) return;
      if (s2 && s2.style.display === 'block') doPairComplete();
      else doPairRequest();
    } else if (mode === 'recover') doRecover();
  };
}

async function loadState() {
  const res = await fetch(setupBase+'/setup/status');
  const st = await res.json();
  if (st.version) document.getElementById('appVersion').textContent = 'v' + st.version;
  defaultSrv = st.default_server_url || '';
  const area = document.getElementById('formArea');
  if (st.paper_key_pending) {
    showPaperKey({
      user_id: st.paper_user_id || '',
      server_role: st.paper_role || '',
      paper_key: st.paper_key || ''
    });
    return;
  }
  if (st.unlocked) { window.location.reload(); return; }
  if (st.has_keystore || setupBase) accountChooser().catch(console.warn);
  if (st.has_keystore) {
    if (!st.needs_passphrase) {
      document.getElementById('subtitle').textContent = 'This device has no passphrase. Unlock to open encollab.';
      area.innerHTML = '<button class="primary" id="unlockBtn">Unlock</button>';
    } else {
      document.getElementById('subtitle').textContent = 'This device is locked. Enter your passphrase to unlock.';
      area.innerHTML = `
      <label>Keystore Passphrase</label>
      <input id="pass" type="password" placeholder="Enter local keystore passphrase" autofocus />
      <label class="rem-label">
        <input id="remUnlock" type="checkbox" />
        Keep unlocked on restarts (trusted endpoint — no password prompt)
      </label>
      <div id="remWarn" class="paper rem-warn">
        <b>Security Warning:</b> Saving auto-unlock writes the local decryption key to <code>autounlock.key</code> (mode 0600) in your client data directory. Anyone with local disk or Docker volume access can unlock your identity and decrypt all team data without your passphrase. Only enable on a trusted, disk-encrypted device.
      </div>
      <button class="primary" id="unlockBtn">Unlock</button>`;
    }
    bindFormActions();
  } else {
    document.getElementById('tabBar').classList.remove('hidden');
    renderMode();
  }
}

function setMode(m, btn) {
  mode = m;
  document.querySelectorAll('.tab').forEach(b => b.classList.remove('active'));
  if (btn) btn.classList.add('active');
  document.getElementById('errBox').style.display = 'none';
  renderMode();
}

function renderMode() {
  stopQrCamera();
  const area = document.getElementById('formArea');
  if (mode === 'register') {
    document.getElementById('subtitle').textContent = 'Register with an invite code.';
    area.innerHTML = `
      <label>Server URL</label>
      <input id="srv" placeholder="https://127.0.0.1:8443" />
      <label>Invite Code</label>
      <input id="inv" placeholder="XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XX" autofocus />
      <label>Display Name (encrypted — never sent to server)</label>
      <input id="name" placeholder="Alice" />
      <label>Local Keystore Passphrase (optional — leave blank to stay unlocked)</label>
      <input id="pass" type="password" placeholder="Leave blank for no passphrase (trusted endpoints only)" />
      <button class="primary" id="regBtn">Register</button>`;
    document.getElementById('srv').value = defaultSrv;
  } else if (mode === 'pair') {
    document.getElementById('subtitle').textContent = 'Link this device to an existing account without touching your 24-word Paper Key.';
    area.innerHTML = `
      <label>Local keystore passphrase (optional · leave blank only on a trusted device)</label>
      <input id="pairPass" type="password" autocomplete="new-password">
      <button id="qrCamera">Scan QR with camera</button>
      <video id="qrVideo" width="300" muted playsinline hidden></video>
      <label>Join by QR image · from Devices &amp; Security</label>
      <input type="file" id="qrImage" accept="image/*">
      <div id="qrJoin"></div>
      <h4>Manual pairing</h4>
      <label>Server URL</label>
      <input id="srv" placeholder="https://127.0.0.1:8443" />
      <label>Your UserID</label>
      <input id="uid" placeholder="u1..." autofocus />
      <button class="primary" id="pairReqBtn">1. Generate Pairing Request</button>
      <div id="pairStep2" class="pair-step">
        <div class="sas" id="pairSas"></div>
        <label>Copy Pairing Request to Device 1 (Devices &amp; Security → Approve Pairing)</label>
        <textarea id="pairReqOut" rows="3" readonly></textarea>
        <label>2. Paste Sealed Approval Bundle from Device 1</label>
        <textarea id="pairAppIn" rows="3" placeholder="Paste approval bundle..."></textarea>
        <button class="primary" id="pairDoneBtn">3. Complete Device Pairing</button>
      </div>`;
    document.getElementById('srv').value = defaultSrv;
  } else {
    document.getElementById('subtitle').textContent = 'Recover your full account & PUK encryption keys using your 24-word Backup Paper Key.';
    area.innerHTML = `
      <label>Server URL</label>
      <input id="srv" placeholder="https://127.0.0.1:8443" />
      <label>Your UserID</label>
      <input id="uid" placeholder="u1..." autofocus />
      <label>24-Word Backup Paper Key</label>
      <textarea id="paper" rows="3" placeholder="word1 word2 ... word24"></textarea>
      <label>Display Name</label>
      <input id="name" placeholder="Alice" />
      <label>New Local Keystore Passphrase (optional — leave blank to stay unlocked)</label>
      <input id="pass" type="password" placeholder="Leave blank for no passphrase (trusted endpoints only)" />
      <button class="primary" id="recBtn">Recover Account &amp; Provision Device</button>`;
    document.getElementById('srv').value = defaultSrv;
  }
  bindFormActions();
}

function showErr(msg) {
  const b = document.getElementById('errBox');
  b.textContent = msg;
  b.style.display = 'block';
}
async function doUnlock() {
  document.getElementById('errBox').style.display = 'none';
  const btn = document.getElementById('unlockBtn');
  if (btn) { btn.disabled = true; btn.textContent = 'Unlocking keystore...'; }
  const rem = !!document.getElementById('remUnlock')?.checked;
  const res = await fetch(setupBase+'/setup/unlock', {
    method:'POST', headers:{'Content-Type':'application/json'},
    body: JSON.stringify({ passphrase: document.getElementById('pass')?.value || '', remember_unlocked: rem })
  });
  if (!res.ok) {
    if (btn) { btn.disabled = false; btn.textContent = 'Unlock'; }
    return showErr(await res.text());
  }
  window.location.reload();
}
function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
}
function showPaperKey(data) {
  document.getElementById('tabBar').classList.add('hidden');
  document.getElementById('subtitle').textContent = 'Identity created. Save your 24-word Backup Paper Key before continuing.';
  document.getElementById('formArea').innerHTML = `
    <div>UserID: <span class="mono">${escapeHtml(data.user_id)}</span></div>
    <div>Role: <b>${escapeHtml(data.server_role)}</b></div>
    <div class="paper" id="paperKeyText"><b>24-Word Backup Paper Key (shown until you confirm):</b><br/><br/>${escapeHtml(data.paper_key)}</div>
    <div class="actions">
      <button type="button" id="copyPaperBtn">Copy</button>
      <button type="button" id="downloadPaperBtn">Download</button>
      <button type="button" id="printPaperBtn">Print</button>
    </div>
    <label class="confirm"><input id="paperSaved" type="checkbox" /> I saved my paper key in a safe place</label>
    <button class="primary" id="paperContinue" disabled>Open encollab</button>`;
  window._paperKey = data.paper_key;
  bindFormActions();
}
async function copyPaperKey() {
  try {
    await navigator.clipboard.writeText(window._paperKey || '');
  } catch (_) {}
}
function downloadPaperKey() {
  const blob = new Blob([window._paperKey || ''], { type: 'text/plain' });
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = 'encollab-paper-key.txt';
  a.click();
  URL.revokeObjectURL(a.href);
}
async function ackPaperKey() {
  const res = await fetch(setupBase+'/setup/paper-key-ack', { method: 'POST' });
  if (!res.ok) return showErr(await res.text());
  window.location.reload();
}
async function doRegister() {
  document.getElementById('errBox').style.display = 'none';
  const btn = document.getElementById('regBtn');
  btn.disabled = true; btn.textContent = 'Registering...';
  try {
    const res = await fetch(setupBase+'/setup/register', {
      method:'POST', headers:{'Content-Type':'application/json'},
      body: JSON.stringify({
        server_url: document.getElementById('srv').value.trim(),
        invite_code: document.getElementById('inv').value.trim(),
        display_name: document.getElementById('name').value.trim(),
        passphrase: document.getElementById('pass').value
      })
    });
    if (!res.ok) { btn.disabled = false; btn.textContent = 'Register'; return showErr(await res.text()); }
    const data = await res.json();
    showPaperKey(data);
  } catch (e) {
    btn.disabled = false; btn.textContent = 'Register';
    showErr(String(e));
  }
}
async function doPairRequest() {
  document.getElementById('errBox').style.display = 'none';
  const res = await fetch(setupBase+'/setup/pair/request', {
    method:'POST', headers:{'Content-Type':'application/json'},
    body: JSON.stringify({
      server_url: document.getElementById('srv').value.trim(),
      user_id: document.getElementById('uid').value.trim()
    })
  });
  if (!res.ok) return showErr(await res.text());
  const data = await res.json();
  document.getElementById('pairStep2').style.display = 'block';
  document.getElementById('pairSas').textContent = 'SAS: ' + data.sas_code;
  document.getElementById('pairReqOut').value = data.request_b64;
}
async function doPairComplete() {
  document.getElementById('errBox').style.display = 'none';
  const res = await fetch(setupBase+'/setup/pair/complete', {
    method:'POST', headers:{'Content-Type':'application/json'},
    body: JSON.stringify({
      server_url: document.getElementById('srv').value.trim(),
      approval_b64: document.getElementById('pairAppIn').value.trim(),
      passphrase: document.getElementById('pairPass').value
    })
  });
  if (!res.ok) return showErr(await res.text());
  window.location.reload();
}
async function doRecover() {
  document.getElementById('errBox').style.display = 'none';
  const btn = document.getElementById('recBtn');
  btn.disabled = true; btn.textContent = 'Verifying SigChain & unwrapping PQ keys...';
  const res = await fetch(setupBase+'/setup/recover', {
    method:'POST', headers:{'Content-Type':'application/json'},
    body: JSON.stringify({
      server_url: document.getElementById('srv').value.trim(),
      user_id: document.getElementById('uid').value.trim(),
      paper_key: document.getElementById('paper').value.trim(),
      display_name: document.getElementById('name').value.trim(),
      passphrase: document.getElementById('pass').value
    })
  });
  if (!res.ok) { btn.disabled = false; btn.textContent = 'Recover Account & Provision Device'; return showErr(await res.text()); }
  window.location.reload();
}

document.querySelectorAll('#tabBar .tab').forEach((btn) => {
  btn.addEventListener('click', () => setMode(btn.dataset.mode, btn));
});
loadState();

let qrSession = null;
function stopQrCamera() {
  if (!qrSession) return;
  const {video,button} = qrSession;
  qrSession = null;
  video.srcObject?.getTracks().forEach(t => t.stop());
  video.srcObject = null;
  video.hidden = true;
  button.textContent = 'Scan QR with camera';
}
window.addEventListener('pagehide',stopQrCamera);
document.addEventListener('visibilitychange',()=>{ if (document.hidden) stopQrCamera(); });

async function startQrCamera() {
  if (qrSession) return stopQrCamera();
  const video = document.getElementById('qrVideo'), button = document.getElementById('qrCamera');
  const join = document.getElementById('qrJoin');
  const session = qrSession = {video,button};
  button.textContent = 'Stop camera';
  join.textContent = 'Point the camera at the pairing code.';
  try {
    if (!navigator.mediaDevices?.getUserMedia) throw new Error('Camera requires HTTPS or localhost.');
    const stream = await navigator.mediaDevices.getUserMedia({video:{facingMode:{ideal:'environment'}, width:{ideal:1280}},audio:false});
    if (qrSession !== session) { stream.getTracks().forEach(t => t.stop()); return; }
    video.srcObject = stream;
    video.hidden = false;
    await video.play();
    while (session === qrSession) {
      const response = await scanQrFrame(video,video.videoWidth,video.videoHeight);
      if (session !== qrSession) return;
      if (response.ok) {
        stopQrCamera();
        return readPairQr({target:document.getElementById('qrImage')},response);
      }
      join.textContent = await response.text();
      await new Promise(r=>setTimeout(r,450));
    }
  } catch(e) {
    if (session === qrSession) {
      stopQrCamera();
      join.textContent = e.message + ' You can also select a QR image.';
    }
  }
}

function scanQrFrame(image,width,height) {
  const canvas = document.createElement('canvas');
  const ratio = Math.min(1,1280/Math.max(width,height));
  const w = canvas.width = Math.round(width*ratio), h = canvas.height = Math.round(height*ratio);
  const ctx = canvas.getContext('2d');
  ctx.drawImage(image,0,0,w,h);
  const rgba = ctx.getImageData(0,0,w,h).data, gray = new Uint8Array(w*h);
  for (let i=0;i<gray.length;i++) gray[i]=(rgba[i*4]+2*rgba[i*4+1]+rgba[i*4+2])/4;
  return fetch(setupBase+'/setup/pair/scan?width='+w+'&height='+h,{method:'POST',body:gray});
}

async function readPairQr(e, response = null) {
  stopQrCamera();
  const picker = e.target, file = picker.files[0];
  if (!file && !response) return;
  const join = document.getElementById('qrJoin');
  const manual = document.getElementById('pairReqBtn');
  const server = document.getElementById('srv'), uid = document.getElementById('uid');
  const json = async (path, options) => {
    const res = await fetch(setupBase+path, {method:'POST', ...options});
    if (!res.ok) throw new Error(await res.text());
    return res.json();
  };
  picker.disabled = true;
  join.textContent = 'Reading code…';
  try {
    if (!response) {
      const image = await createImageBitmap(file);
      try { response = await scanQrFrame(image,image.width,image.height); }
      finally { image.close(); }
    }
    if (!response.ok) throw new Error(await response.text());
    const code = await response.json();
    if (!join.isConnected) return;
    server.value = code.server_url;
    uid.value = code.user_id;
    join.textContent = 'Check the server and account below before joining.';
    const button = document.createElement('button');
    button.textContent = 'Join ' + code.server_url;
    join.append(button);
    const relay = start => json('/setup/pair/qr',{headers:{'Content-Type':'application/json'},body:JSON.stringify({code,start})});
    button.onclick = async () => {
      document.getElementById('qrCamera').disabled = true;
      server.value = code.server_url;
      uid.value = code.user_id;
      manual.disabled = server.disabled = uid.disabled = picker.disabled = true;
      document.getElementById('pairPass').readOnly = true;
      join.textContent = 'Requesting pairing…';
      try {
        const result = await relay(true);
        if (!join.isConnected) return;
        document.getElementById('pairReqOut').value = result.request;
        join.textContent = 'Compare this code on both devices before approving: ' + result.sas;
        join.className = 'sas';
        while (join.isConnected) {
          await new Promise(r => setTimeout(r,2000));
          if (!join.isConnected) return;
          const {approval} = await relay(false);
          if (!approval || !join.isConnected) continue;
          join.textContent = 'Approved. Completing setup…';
          document.getElementById('pairAppIn').value = approval;
          document.getElementById('pairStep2').style.display = 'block';
          await doPairComplete();
          return;
        }
      } catch(err) {
        join.textContent = err.message;
        document.getElementById('pairStep2').style.display = 'block';
        document.getElementById('qrCamera').disabled = false;
        manual.disabled = server.disabled = uid.disabled = picker.disabled = false;
        document.getElementById('pairPass').readOnly = false;
      }
    };
  } catch(err) { join.textContent = err.message; }
  finally { picker.value = ''; picker.disabled = false; }
}
