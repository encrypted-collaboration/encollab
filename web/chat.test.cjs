// Run with Playwright Core and Chrome from the repository root.
const { chromium } = require('playwright-core');
const assert = require('node:assert/strict');

(async () => {
  const browser = await chromium.launch({
    channel: 'chrome',
    args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream']
  });
  try {
    const page = await browser.newPage();
    page.setDefaultTimeout(7000);
    const errors = [];
    page.on('pageerror', e => {
      console.log('error', e.message);
      errors.push(e);
    });
    await page.addInitScript(() => {
      window.WebSocket = class {
        constructor(url) {
          if (url.endsWith('/_accounts/ws')) window.accountSocket = this;
          else window.sock = this;
          setTimeout(() => this.onopen?.(), 10);
        }
      };
    });
    let rows = [{
        id: 1,
        sender: 'u1bob',
        text: 'Hello',
        timestamp: 1234,
        name: ''
      }],
      profile = {
        name: '',
        text: 'Out'
      };
    let offlineDM = false, releaseHistory;
    let camera = false,
      mode = false;
    const requests = [];
    const second = '/a/'+'b'.repeat(32);
    const scoped = [], writes = [];
    let invites = ['active','expired','disabled'].map(label=>({
      invite_id:label+'-invite', target_role:'ordinary', remaining_uses:1,
      expires_at_ms:label==='expired'?1:null, disabled:label==='disabled', created_at_ms:1
    }));
    let calendarQueries = 0;
    let multiple = false, workLocked = false;
    const storage = {cache_mib:1024,dm_days:365,pending:1,directory:4096,database:2048,reusable:64,
      dm:30,pending_dm:12,spaces:[{manage:true,space:'t1team',label:'Home team',chunks:1000,git:2000,pending_bytes:50,
      items:[{kind:'git',name:'waiting',pending:true,bytes:2000},{kind:'file',name:'travel.txt',bytes:600}]}]};
    const adminOps=[], historyOps=[];
    await page.route('**/*', async r => {
      const req = r.request(),
        u = new URL(req.url()),
        other = u.pathname.startsWith(second+'/'),
        p = other ? u.pathname.slice(second.length) : u.pathname;
      if (multiple && p.startsWith('/api/')) {
        scoped.push(u.pathname);
        if (req.method()!=='GET') writes.push(req.method()+' '+u.pathname);
      }
      if (p === '/_accounts') {
        if (req.method()==='POST') return r.fulfill({json:{base:second}});
        if (!multiple) return r.fulfill({json:[{
          base:'', unlocked:true, user:'u1me', name:'Me', server:'https://home.example',
          teams:[{team_id:'t1team',role:'write',name:'Team'}], recent:[],
          connected:true, server_version:'1.2.3', server_version_state:'known'
        }]});
        return r.fulfill({json:['',second].map(base=>base && workLocked ? {base,unlocked:false} : ({
          base, unlocked:true, user:base?'u1work':'u1me', name:base?'Work':'Home',
          server:base?'https://work.example':'https://home.example',
          teams:[{team_id:'t1team',role:'write',name:base?'Work team':'Home team'}],recent:[],
          connected: base ? false : true,
          server_version: base ? null : '1.2.3',
          server_version_state: base ? 'unavailable' : 'known'
        }))});
      }
      if (multiple && p === '/_accounts/query') {
        const query = req.postDataJSON();
        if (query.view==='agenda') calendarQueries++;
        const results = label => query.view==='agenda'
          ? [{space_id:'t1team',event_id:'e1',title:label+' event',start_ms:Date.now(),end_ms:Date.now()+3600000}]
          : [{title:label+' result',kind:'chat',key:'general',space:'t1team'}];
        return r.fulfill({json:{'':results('Home'),[second]:results('Work')}});
      }
      if (p.startsWith('/api/')) requests.push(req.method() + ' ' + p);
      if (p === '/api/storage/history') {
        const reqBody=req.postDataJSON();
        historyOps.push(reqBody);
        return r.fulfill({json:{token:'confirm-me',applied:!!reqBody.confirmation,chunks:3,snapshots:1,events:4,bytes:2048,body_bytes:100}});
      }
      if (p === '/api/storage') {
        if(req.method()==='GET') return r.fulfill({json:storage});
        const x=req.postDataJSON();
        if(x.op==='settings') storage.cache_mib=x.cache_mib;
        if(x.op==='pin') storage.spaces[0].items[1].pinned=true;
        return r.fulfill({status:204,body:''});
      }
      if (p === '/api/admin/storage') {
        const x=req.postDataJSON();
        adminOps.push(x);
        return r.fulfill({json:{grace_days:7,warn_below_bytes:1024,eligible_packs:2,logical_bytes:1024,
          spaces:[{space:'t1team',logical_bytes:2000,quota:0},{space:'u1me',logical_bytes:100,quota:0},{space:'u1bob',logical_bytes:50,quota:0},{space:'u1unknown',logical_bytes:10,quota:0}]}});
      }
      if (p === '/') return r.fulfill({
        path: 'web/' + (mode ? 'onboarding' : 'index') + '.html'
      });
      if (p.startsWith('/assets/')) return r.fulfill({
        path: 'web/' + p.slice(8)
      });
      if (p.endsWith('/live_doc') && req.method()==='GET') return r.fulfill({
        json:{path:u.searchParams.get('path') || 'notes.md', content:'# Hello\n\nLive merged'}
      });
      if (p.endsWith('/live_doc/presence')) return r.fulfill({status:204, body:''});
      if (p==='/api/admin/invites') return r.fulfill({json:invites});
      if (p.startsWith('/api/admin/invites/') && req.method()==='DELETE') {
        invites = invites.filter(i=>p.endsWith('/bulk/expired') ? !i.expires_at_ms : !p.endsWith('/by-id/'+i.invite_id));
        return r.fulfill({status:204});
      }
      let json = [];
      if (p.endsWith('/channel_notifications')) json = req.postDataJSON().mode;
      if (p === '/api/server-version') return r.fulfill({
        contentType: 'application/json',
        body: JSON.stringify(other ? '2.0.0-rc.1' : multiple ? null : '1.2.3')
      });
      if (p === '/api/me') json = {
        user_id: other?'u1work':'u1me',
        display_name: 'Me',
        server_role: 'owner'
      };
      if (p === '/api/teams') json = [{
        team_id: 't1team',
        name: 'Team',
        role: 'admin'
      }];
      if (p === '/api/contacts') json = [{
        user_id: 'u1bob',
        display_name: 'Bob Smith',
        accepted: true
      }];
      if (p.endsWith('/members')) json = [{
        user_id: 'u1me',
        display_name: 'Me'
      }, {
        user_id: 'u1bob',
        display_name: 'Bob Smith',
        role: 'admin'
      }];
      if (p === '/api/direct/peers') json = [['u1bob', 1, 1]];
      if (p === '/api/direct' && offlineDM && !u.searchParams.has('profile')) {
        if (req.method()==='POST') {
          const {text} = req.postDataJSON();
          return r.fulfill({json:{previous:0,row:{pending:true,id:2**52+1,sender:'u1me',text,timestamp:13000}}});
        }
        if (u.searchParams.has('local')) return r.fulfill({json:[rows[0]]});
        await new Promise(resolve=>{releaseHistory=resolve;});
        return r.fulfill({status:500,body:'I/O error'});
      }
      if (p === '/api/direct') {
        if (req.method() === 'POST') {
          const x = req.postDataJSON();
          json = rows.length + 1;
          rows.push({
            ...x,
            sender: 'u1me',
            timestamp: 12345,
            id: json
          });
          if (x.receipt) json = { previous:json-1, row:rows.at(-1) };
        } else json = u.searchParams.has('profile') ? [profile] : rows.filter(m => m.id > Number(u.searchParams.get('after')));
      }
      if (p === '/setup/status') json = {};
      if (p === '/setup/pair/scan') {
        camera = true;
        json = {
          user_id: 'u1me',
          server_url: 'https://example.org'
        };
      }
      return r.fulfill({
        json
      });
    });
    await page.goto('http://localhost:8050/');
    await page.waitForSelector('.brand-ver:has-text("Client v")');
    assert.equal(await page.locator('#serverVersion, #wsStatus, .sidebar-footer').count(), 0);
    assert.equal((await page.locator('.brand-ver').textContent()).includes('Server'), false);
    await page.waitForSelector('.workspace-group small:has-text("home.example · v1.2.3")');
    await page.waitForSelector('.workspace-group small:has-text("Connected")');
    await page.waitForSelector('#accountLink:has-text("Connected")');
    await page.waitForFunction(() => typeof window.sock?.onmessage === 'function');
    const outbox = (payload, attention = false) => page.evaluate(frame =>
      sock.onmessage({data: JSON.stringify(frame)}), {kind:'outbox', payload, attention});
    await outbox(2);
    assert.match(await page.textContent('#outboxStatus'), /2 pending sync/);
    assert(await page.isVisible('#outboxStatus'));
    await outbox(1, true);
    assert.match(await page.textContent('#outboxStatus'), /check client log/);
    await outbox(0);
    assert(await page.isHidden('#outboxStatus'));
    await page.waitForSelector('#chatIn');
    await page.fill('#chatIn', 'Hi @bo');
    await page.waitForSelector('#refAcPopup .active');
    await page.press('#chatIn', 'Enter');
    assert((await page.inputValue('#chatIn')).includes('user:u1bob'));
    await page.click('.dm-row.dm-unread');
    await page.waitForSelector('#msg-dm-1');
    assert.equal(await page.locator('.dm-unread').count(), 0);
    assert.equal(await page.inputValue('#chatIn'), '');
    requests.length = 0;
    await page.fill('#chatIn', 'Hi Bob');
    await page.press('#chatIn', 'Enter');
    await page.waitForSelector('#msg-dm-2');
    await page.hover('#msg-dm-1');
    await page.click('#msg-dm-1 [data-chat-action=react]');
    await page.waitForSelector('.react-pill.mine');
    assert.deepEqual(requests, ['POST /api/direct','POST /api/direct']);
    requests.length = 0;
    const push = (kind, row, previous) => page.evaluate(({kind,row,previous}) => sock.onmessage({
      data:JSON.stringify({kind, space_id:'u1me', payload:{
        row, previous, direct_peer:'u1bob', channel_id:'dm-u1bob', message_id:'dm-'+row.id,
        author_id:row.sender, snippet:'Reacted 👍', timestamp_ms:row.timestamp
      }})
    }), {kind,row,previous});
    await push('direct_changed',rows[2],2);
    await page.evaluate(() => loadDirect('u1bob'));
    assert.deepEqual(requests, [], 'a current conversation should reopen locally');
    assert.equal(await page.locator('#msg-dm-1 .react-pill.mine').count(),1);
    await page.fill('#chatIn','unfinished');
    const composer = await page.locator('#chatIn').elementHandle();
    // Unrelated DMs can consume IDs 4..6. The conversation cursor is still 3.
    const reaction = {id:7,sender:'u1bob',name:'',text:'',timestamp:12346,
      action:{kind:'react',target:2,emoji:'👍',added:true}};
    rows.push(reaction);
    await push('chat_message',reaction,3);
    await page.waitForSelector('#msg-dm-2 .react-pill');
    assert.equal(await composer.evaluate(el=>el.isConnected && el.value),'unfinished');
    assert.deepEqual(requests,[]);
    // Only an actual missed record requires a delta read.
    rows.push({id:8,sender:'u1bob',name:'',text:'missed',timestamp:12347});
    rows.push({...reaction,id:9,action:{...reaction.action,added:false}});
    await push('direct_changed',rows.at(-1),8);
    await page.waitForSelector('#msg-dm-8');
    assert.equal(await page.locator('#msg-dm-2 .react-pill').count(),0);
    assert.deepEqual(requests,['GET /api/direct']);
    console.log('Verified one write per send, no reads on live delivery, one read for a cursor gap');
    requests.length = 0;
    profile.text = "Online";
    profile.name = await page.evaluate(() => document.createElement('canvas').toDataURL('image/jpeg'));
    await page.evaluate(profile => sock.onmessage({
      data: JSON.stringify({
        kind: 'profile_changed',
        space_id: 'u1bob',
        payload: JSON.stringify({...profile,id:11})
      })
    }), profile);
    await page.waitForFunction(() => document.querySelector('#dmStatus').textContent === 'Online');
    await page.waitForSelector('#directList [data-profile="u1bob"] canvas');
    assert.deepEqual(requests,[]);
    profile.name = '';
    await page.evaluate(() => sock.onmessage({
      data: JSON.stringify({
        kind: 'direct_resync'
      })
    }));
    await page.waitForSelector('#directList [data-profile="u1bob"] canvas', {
      state: 'detached'
    });
    await page.click('button:has-text("# general")');
    await page.waitForSelector('#chatIn');
    assert((await page.inputValue('#chatIn')).includes('user:u1bob'));
    requests.length = 0;
    rows.push({...reaction,id:10});
    await push('chat_message',rows.at(-1),9);
    await page.waitForSelector('#chatNotifPopup:has-text("Reacted")');
    assert.deepEqual(requests,[]);
    await page.waitForSelector('.dm-unread');
    await page.click('#chatNotifPopup');
    await page.waitForSelector('#msg-dm-1');
    console.log("DM, alert, unread, draft isolation, profile status, reactions, mentions passed");
    // Each route gets its initial data once. Pushed rows (including a
    // calendar in another space) must update the DOM without fetches.
    const delta = (data,space='t1team') => page.evaluate(([data,space]) =>
      sock.onmessage({data:JSON.stringify({kind:'space_change',space_id:space,
        payload:JSON.stringify(data)})}),[data,space]);
    const tab = async name => {
      await page.evaluate(async name => { state.tab = name; await render(); },name);
      requests.length = 0;
    };
    await page.click('button:has-text("# general")');
    await page.waitForSelector('#chatIn');
    offlineDM = true;
    await page.evaluate(()=>{directHistory.clear(); directReady=false;});
    const blocked = page.waitForRequest(req=>req.url().includes('remote=true'));
    await page.click('.dm-row');
    await blocked;
    await page.waitForSelector('#msg-dm-1');
    await page.fill('#chatIn','saved in flight');
    await page.press('#chatIn','Enter');
    await page.waitForSelector('.msg-item:has-text("saved in flight"):has-text("Pending sync")');
    await page.click('button:has-text("# general")');
    await page.waitForSelector('#channelNotifications');
    offlineDM = false;
    releaseHistory();
    await page.waitForFunction(()=>!directHistory.get('u1bob').loading);
    assert(await page.isVisible('#channelNotifications'));
    assert.equal(await page.locator('.alert-banner:has-text("I/O error")').count(),0);
    console.log('Cached DMs, queued send and channel switch with stalled server passed');
    await page.fill('#chatIn','keep my draft');
    requests.length = 0;
    const selector = page.locator('#channelNotifications');
    assert.equal(await selector.inputValue(),'all');
    assert.deepEqual(await selector.locator('option').allTextContents(),
      ['All messages and threads','Messages and replies to me','Only @mentions','Never notify']);
    for (const mode of ['messages','mentions','never','all']) {
      await selector.selectOption(mode);
      await page.waitForFunction(m => !document.querySelector('#channelNotifications').disabled &&
        window._curChan.notification_mode === m,mode);
    }
    assert.deepEqual(requests,Array(4).fill('POST /api/spaces/t1team/channel_notifications'));
    requests.length = 0;
    await delta({type:'channel_notifications',channel_id:'general',mode:'never'});
    assert.equal(await selector.inputValue(),'never');
    await delta({type:'channel_notifications',channel_id:'other',mode:'all'});
    const row = {message_id:'m1',channel_id:'general',author_id:'u1bob',body_md:'channel update',
      timestamp_ms:Date.now(),reactions:[]};
    await delta({type:'message',channel_id:'general',message_id:'m1',row});
    await page.waitForSelector('#msg-m1');
    row.reactions = [['👍',['u1me']]];
    await delta({type:'message',channel_id:'general',message_id:'m1',row});
    await page.waitForSelector('#msg-m1 .react-pill');
    assert.equal(await selector.inputValue(),'never');
    console.log('Channel preferences, linked-device update and silent rendering passed');
    assert.equal(await page.inputValue('#chatIn'),'keep my draft');
    await delta({type:'files',path:'other',rows:[]});
    assert.deepEqual(requests,[]);
    await tab('calendar');
    const now = Date.now();
    await delta({type:'calendar',id:'c',row:{space_id:'u1me',event_id:'c',title:'WebSocket meeting',
      start_ms:now,end_ms:now+60000,rsvps:[]}},'u1me');
    await page.waitForSelector('.cal-chip:has-text("WebSocket meeting")');
    await delta({type:'calendar',id:'c',row:null},'u1me');
    assert.equal(await page.locator('.cal-chip').count(),0);
    assert.deepEqual(requests,[]);
    await tab('files');
    await delta({type:'files',path:'notes.md',rows:[{path:'notes.md',total_size:123,is_live_doc:true}]});
    await page.waitForSelector('.file-row:has-text("123 B")');
    await delta({type:'files',path:'notes.md',rows:[]});
    assert.equal(await page.locator('.file-row').count(),0);
    assert.deepEqual(requests,[]);
    const file = {path:'notes.md',version_id:'v1',total_size:5,is_live_doc:true,mime_type:'text/markdown'};
    const origin = await page.evaluate(async file => {
      state.activeFile = file;
      document.getElementById('content').innerHTML = '<textarea id="liveMdEditor">saved</textarea>';
      const input = document.getElementById('liveMdEditor');
      input.focus();
      await writeLiveDoc(state.space,file.path,input.value);
      input.value = 'new draft';
      markDocDirty();
      return editorOrigin;
    },file);
    const change = {type:'files',path:file.path,rows:[{...file,version_id:'v2'}],content:'saved'};
    await delta({...change,editor_origin:origin});
    await page.waitForFunction(() => state.activeFile.version_id === 'v2');
    assert.equal(await page.locator('#newVersion').count(),0);
    assert.equal(await page.inputValue('#liveMdEditor'),'new draft');
    assert(await page.evaluate(() => state.docDirty && document.activeElement.id === 'liveMdEditor'));
    await delta({...change,editor_origin:'another-tab',content:'remote'});
    await page.waitForSelector('#newVersion:has-text("File changed")');
    assert.equal(await page.inputValue('#liveMdEditor'),'new draft');
    await page.evaluate(() => { clearDocDirty(); state.activeFile = null; });
    console.log('Local save preserves draft and focus, another editor prompts reload');
    await page.evaluate(async file => {
      state.activeFile = file;
      state.mdViewMode = 'read';
      state.docDirty = false;
      currentView.files = [file];
      await renderFiles(document.getElementById('content'), [file], {content:'# Hello\n\nOriginal'});
    }, file);
    await page.click('#content button:has-text("Copy Link")');
    await delta({type:'files',path:file.path,rows:[{...file,version_id:'v3'}],content:'# Hello\n\nLive merged'});
    await page.waitForSelector('#liveMdPreview:has-text("Live merged")');
    assert.equal(await page.locator('#newVersion').count(),0);
    await page.click('#content button:has-text("Edit")');
    await page.waitForSelector('#liveMdEditor');
    await page.click('#liveMdEditor');
    await delta({type:'files',path:file.path,rows:[{...file,version_id:'v4'}],content:'# Hello\n\nFocused merge'});
    await page.waitForFunction(() => document.getElementById('liveMdEditor')?.value.includes('Focused merge'));
    assert.equal(await page.locator('#newVersion').count(),0);
    await page.fill('#liveMdEditor','# Hello\n\nLocal dirty draft');
    await delta({type:'files',path:file.path,rows:[{...file,version_id:'v5'}],content:'# Hello\n\nRemote dirty'});
    await page.waitForSelector('#newVersion:has-text("File changed")');
    assert.equal(await page.inputValue('#liveMdEditor'),'# Hello\n\nLocal dirty draft');
    await page.evaluate(() => clearDocDirty());
    await delta({type:'files',path:file.path,rows:[]});
    await page.waitForSelector('#newVersion:has-text("File deleted")');
    await page.evaluate(() => { state.activeFile = null; state.docDirty = false; });
    console.log('Clean markdown live-merges; dirty edits and deletes still prompt reload');
    await tab('issues');
    await delta({type:'issue',id:'i',row:{title:'Live task',issue_id:'i',issue_key:'ENG-5',tags:[],
      status:'Backlog',priority:'medium',reporter_id:'u1me'}});
    await page.waitForSelector('#content:has-text("Live task")');
    assert.deepEqual(requests,[]);
    await tab('git');
    await delta({type:'repo',row:{repo_name:'live-repo'}});
    await page.waitForSelector('#content:has-text("live-repo")');
    assert.deepEqual(requests,[]);
    await page.evaluate(async () => { state.activeRepo='live-repo';state.activeRepoView='branches';await render(); });
    requests.length = 0;
    await delta({type:'git_ref',repo:'live-repo',ref_name:'refs/heads/main',oid:'abcd1234567890'});
    await page.waitForSelector('#content:has-text("abcd123456")');
    await delta({type:'pr',row:{pr_id:'p',pr_key:'PR-1',repo_name:'live-repo',state:'open'}});
    assert.equal(await page.textContent('#prTab'),'Pull Requests (1)');
    assert.deepEqual(requests,[]);
    console.log('Verified chat, calendar, files, issues, repo, branch and PR pushes without HTTP');
    const tasks = ['Older','Complete','Mine','Recent'].map((title,n)=>({
      issue_id:String(n), issue_key:'ENG-'+n, title, tags:[], status:n===1?'Done':'Backlog',
      priority:'High', assignee_id:n===2?'u1me':null, updated_at_ms:now-(n<2?40:1)*86400000,
      custom_fields:[['Location',n===2?'Berlin':'Paris'],['encollab.due_at_ms',String(now-1000)]]
    }));
    tasks[1].description_md = 'Fix C++ build';
    tasks[3].tags = ['follow-up'];
    await page.route('**/workspace', r=>r.fulfill({json:{issue_fields:['Location','Cost center']}}));
    let teamViews = [];
    await page.route('**/issue-views', r=>{
      if (r.request().method()==='POST') {
        const body = r.request().postDataJSON();
        const view_id = body.view_id || 'team-view-1';
        teamViews = teamViews.filter(v=>v.view_id!==view_id && v.name!==body.name)
          .concat([{view_id, name:body.name, filter:body.filter, list:body.list, author_id:'u1me'}]);
        return r.fulfill({json:{view_id}});
      }
      return r.fulfill({json:teamViews});
    });
    await page.route('**/issue-views/*', r=>{
      const id = decodeURIComponent(r.request().url().split('/').pop());
      teamViews = teamViews.filter(v=>v.view_id!==id);
      return r.fulfill({status:204, body:''});
    });
    let createdIssue;
    await page.route('**/issues',r=>{
      if (r.request().method()==='POST') createdIssue=r.request().postDataJSON();
      return r.fulfill({json:tasks});
    });
    await tab('issues');
    assert.equal(await page.locator('.issue-card.issue-late').count(),3);
    await page.click('button:has-text("New Issue")');
    await page.fill('#niTitle','Sample');
    await page.fill('#niField1','Sales');
    await page.fill('#niDue','2032-01-02T12:00');
    await page.click('button:has-text("Create Issue")');
    await page.waitForSelector('#niTitle',{state:'hidden'});
    assert.deepEqual(createdIssue.custom_fields[0],['Cost center','Sales']);
    assert.equal(createdIssue.custom_fields[1][0],'encollab.due_at_ms');
    await page.click('button:has-text("List view")');
    await page.selectOption('[aria-label="Match rules"]','OR');
    await page.click('button:has-text("+ Group")');
    const nested=page.locator('.issue-group .issue-group');
    await nested.getByText('+ Rule',{exact:true}).click();
    await nested.locator('[aria-label="Field"]').selectOption('updated');
    await nested.locator('[aria-label="Comparison"]').selectOption('<');
    await nested.locator('[aria-label="Date type"]').selectOption('days');
    await nested.getByText('+ Rule',{exact:true}).click();
    await nested.locator('[aria-label="Comparison"]').last().selectOption('<>');
    await nested.locator('[aria-label="Value"]').selectOption('Done');
    await page.locator('#rootGroup button').first().click();
    await page.locator('[aria-label="Field"]').last().selectOption('assignee_id');
    await page.click('#issueColumns summary');
    await page.locator('#issueColumns label:has-text("Location")').click();
    await page.fill('#viewName','Stale or mine');
    await page.click('#saveView');
    const titles = page.locator('#issueTable tbody td:nth-child(3)');
    await page.waitForFunction(()=>document.querySelectorAll('#issueTable tbody tr').length===2);
    assert.deepEqual(await titles.allTextContents(),['Mine','Older']);
    await page.click('th[data-sort="cf:Location"] button');
    await page.click('th[data-sort="cf:Location"] button');
    assert.deepEqual(await titles.allTextContents(),['Older','Mine']);
    await page.click('#clearRules');
    await page.waitForFunction(()=>document.querySelectorAll('#issueTable tbody tr').length===4);
    await page.selectOption('#issueViews','local:Stale or mine');
    await page.waitForFunction(()=>document.querySelectorAll('#issueTable tbody tr').length===2);
    await page.evaluate(async()=>{loadIssuePrefs(); await render();});
    assert.deepEqual(await titles.allTextContents(),['Mine','Older']);
    assert.equal(await page.locator('th[data-sort="cf:Location"]').count(),1);
    await page.fill('#viewName','Team stale');
    await page.click('#saveTeamView');
    await page.waitForSelector('#issueViews option[value="team:team-view-1"]', {state:'attached'});
    await page.click('#clearRules');
    await page.waitForFunction(()=>document.querySelectorAll('#issueTable tbody tr').length===4);
    await page.selectOption('#issueViews','team:team-view-1');
    await page.waitForFunction(()=>document.querySelectorAll('#issueTable tbody tr').length===2);
    assert.deepEqual(await titles.allTextContents(),['Mine','Older']);
    await page.click('#clearRules');
    await page.waitForFunction(()=>document.querySelectorAll('#issueTable tbody tr').length===4);
    await page.locator('#rootGroup button').first().click();
    await page.selectOption('[aria-label="Field"]','cf:Location');
    await page.selectOption('[aria-label="Comparison"]','one of');
    await page.fill('[aria-label="Value"]','Berlin');
    await page.click('button:has-text("+ Value")');
    await page.locator('[aria-label="Value"]').last().fill('London');
    await page.click('button:has-text("Apply filters")');
    await page.waitForFunction(()=>document.querySelectorAll('#issueTable tbody tr').length===1);
    assert.deepEqual(await titles.allTextContents(),['Mine']);
    assert.deepEqual(await page.evaluate(()=>{
      const date=new Date(2026,4,3,13).getTime();
      return ['week','month','year'].map(mode=>toLocalDatetimeInput(new Date(issueDate(mode,'',date))));
    }),['2026-04-27T00:00','2026-05-01T00:00','2026-01-01T00:00']);
    await page.evaluate(()=>sock.onmessage({data:JSON.stringify({
      kind:'issue_due',space_id:'t1team',payload:{issue_id:'2',title:'Issue due',body:'ENG-2 is due'}
    })}));
    await page.waitForSelector('#chatNotifPopup:has-text("ENG-2 is due")');
    await page.click('button:has-text("Kanban Board")');
    await page.selectOption('#boardView',{label:'Stale or mine'});
    await page.waitForFunction(()=>document.querySelectorAll('.issue-card').length===2);
    const board = page.locator('.kanban');
    assert.deepEqual(await board.locator('.issue-card b').allTextContents(),['Older','Mine']);
    assert.equal(await board.locator('[data-status="Backlog"] > .row .pill').textContent(),'2');
    await page.evaluate(async()=>{loadIssuePrefs(); await render();});
    assert.equal(await page.inputValue('#boardView'),'local:Stale or mine');
    const quickSearch = async text => {
      const box = page.getByPlaceholder('Quick search', {exact:true});
      await box.fill(text);
      await box.press('Enter');
      await page.waitForFunction(()=>!loadingView);
    };
    await quickSearch('ERLi');
    assert.deepEqual(await board.locator('.issue-card b').allTextContents(),['Mine']);
    await quickSearch('');
    await page.selectOption('#boardView','');
    await page.waitForFunction(()=>document.querySelectorAll('.issue-card').length===4);
    await page.click('button:has-text("List view")');
    await page.waitForSelector('#issueTable');
    assert.deepEqual(await titles.allTextContents(),['Mine']);
    await page.click('#clearRules');
    await page.waitForFunction(()=>document.querySelectorAll('#issueTable tbody tr').length===4);
    const searches = [['pLeTe','Complete'], ['c++ bu','Complete'],
      ['follow-up','Recent'], ['berl','Mine'], ['ENG-0','Older']];
    for (const [query,title] of searches) {
      await quickSearch(query);
      assert.deepEqual(await titles.allTextContents(),[title]);
    }
    await quickSearch('');
    await page.locator('#rootGroup button').first().click();
    await page.selectOption('[aria-label="Field"]',{label:'Any field'});
    for (const [query,title] of searches) {
      await page.fill('#issueRules input',query);
      await page.click('button:has-text("Apply filters")');
      await page.waitForFunction(()=>!loadingView);
      assert.deepEqual(await titles.allTextContents(),[title]);
    }
    await page.unroute('**/issues');
    await page.unroute('**/workspace');
    await page.unroute('**/issue-views');
    await page.unroute('**/issue-views/*');
    console.log('Issue creation, nested filters, columns, saved views, sort and deadlines passed');
    assert.equal(await page.evaluate(()=>typeof renderSheetEditorHtml),'undefined');
    await page.evaluate(()=>loadSheetEditor());
    const workbook = await page.evaluate(async () => {
      document.getElementById('content').innerHTML =
        renderSheetEditorHtml('roundtrip.sheet',JSON.stringify([['5','a  & b\nx'],['7','Ω']]));
      attachSheetHandlers();
      addSheet('New York');
      commitCellValue(0,0,'=SUM(Sheet1!A1:A2)');
      const file = makeOds();
      const sheets = await parseOds(file);
      const xml = (await odsContent(file)).replace('</table:table>',
        '<table:table-row table:number-rows-repeated="1048574"><table:table-cell table:number-columns-repeated="16384"/></table:table-row></table:table>');
      const padded = await parseOds(odsZip([['content.xml',xml]]));
      if (padded[0].grid.length !== 2) throw Error('Expected trailing blank rows to be trimmed');
      const total = evalSheetCellDisplay(0,0,state.sheetData);
      clearDocDirty();
      return [sheets.map(t=>t.name),sheets[0].grid[0][1],sheets[1].grid[0][0],total];
    });
    assert.deepEqual(workbook,[['Sheet1','New York'],'a  & b\nx','=SUM(Sheet1!A1:A2)','12']);
    console.log('Multi-sheet ODS round trip passed');
    await page.click('#sheetFile summary');
    await page.waitForSelector('#sheetFile button:has-text("Export ODS")');
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('#sheetFile').evaluate(el=>el.open),false);
    await page.click('.sheet-strip button:has-text("Sheet1")');
    await page.click('.sheet-tabs button:has-text("Rename")');
    await page.fill('#sheetName','New York');
    await page.press('#sheetName','Enter');
    await page.waitForSelector('#sheetNameError:has-text("already exists")');
    await page.fill('#sheetName','Quarter One');
    await page.press('#sheetName','Enter');
    await page.waitForSelector('.sheet-strip button:has-text("Quarter One")');
    await page.click('.sheet-strip button:has-text("New York")');
    assert.equal(await page.inputValue('#sheetFormulaBar'),"=SUM('Quarter One'!A1:A2)");
    await page.evaluate(() => clearDocDirty());
    console.log('Sheet file menu and rename passed');
    await page.click('[data-tab=storage]');
    await page.waitForSelector('#storagePanel');
    await page.fill('#storageSearch','waiting');
    assert(await page.locator('.storage-item button:has-text("Clear cache")').isDisabled());
    await page.fill('#storageSearch','travel');
    await page.click('.storage-item button:has-text("Pin offline")');
    await page.waitForFunction(()=>!document.querySelector('#storagePanel').inert);
    await page.fill('#storageSearch','travel');
    await page.waitForSelector('.storage-item button:has-text("Unpin")');
    await page.fill('[name=cache_mib]','256');
    await page.click('#cacheSettings button');
    await page.waitForFunction(()=>document.querySelector('[name=cache_mib]').defaultValue==='256');
    const historyBox = await page.locator('input[name=history]').boundingBox();
    const historyLabel = await page.locator('.storage-history-option label').boundingBox();
    assert(historyBox && historyLabel);
    assert(historyBox.width < 40, 'history checkbox should stay compact');
    assert(Math.abs(historyBox.y - historyLabel.y) < 8, 'history checkbox should sit on the same line as the erase text');
    await page.check('input[name=history]');
    await page.click('#historyForm button');
    await page.waitForSelector('#modalBody:has-text("3 file chunks")');
    await page.click('#modalBody button:has-text("Cancel")');
    assert.deepEqual(historyOps,[{space:'t1team',days:30,history:true}]);
    await page.click('#historyForm button');
    await page.click('#modalBody button:has-text("Remove permanently")');
    await page.waitForSelector('#historyResult:has-text("Cleanup completed")');
    assert.equal(historyOps[2].confirmation,'confirm-me');
    await page.click('#inspectDisk');
    await page.waitForSelector('#quotaRows');
    const quotaText = await page.locator('#quotaRows').innerText();
    assert.match(quotaText, /Team/);
    assert.match(quotaText, /\bMe\b/);
    assert.match(quotaText, /Bob Smith/);
    assert.match(quotaText, /u1unknown/);
    assert.equal(await page.locator('#quotaRows b:has-text("u1unknown")').count(), 0);
    await page.click('#previewCleanup');
    await page.waitForSelector('#modalBody:has-text("2 eligible packs")');
    await page.click('#modalBody button:has-text("Cancel")');
    assert.deepEqual(adminOps.map(x=>x.op),['report','preview']);
    await page.locator('input[name=quota]').first().fill('10');
    await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/admin/storage')),page.locator('button:has-text("Set quota")').first().click()]);
    assert.deepEqual(adminOps[2],{op:'quota',space:'t1team',bytes:10485760});
    console.log('Storage settings, protected Git cache, pins, dry run and quota passed');
    multiple = true;
    await page.goto('http://localhost:8050/');
    await page.waitForSelector('.workspace-group:has-text("Work team")');
    await page.waitForSelector('.workspace-group:has-text("Home") small:has-text("home.example · v1.2.3")');
    await page.waitForSelector('.workspace-group:has-text("Work") small:has-text("unavailable")');
    await page.waitForSelector('.workspace-group:has-text("Work") small:has-text("Offline")');
    await page.waitForSelector('#accountLink:has-text("Connected")');
    assert.equal(await page.locator('.workspace-link:has-text("Server"), .workspace-link:has-text("Offline"), .workspace-link:has-text("Connected")').count(), 0);
    assert.equal(await page.locator('.workspace-link:visible').count(),4);
    await page.evaluate(base=>accountSocket.onmessage({data:JSON.stringify({
      base,id:'alert1',kind:'chat_message',time:Date.now(),space:'t1team',route:'/#/t1team/chat/general'
    })}),second);
    await page.waitForSelector('#otherUnread:has-text("(1)")');
    await page.click('[data-tab=activity]');
    await page.waitForSelector('#accountPanel:has-text("Work team")');
    await page.click('[data-tab=calendar]');
    const workChip = page.locator('.cal-chip:has-text("Work event")').first();
    await workChip.waitFor();
    await page.waitForSelector('.cal-chip:has-text("Home event")');
    const workToggle = page.locator('.calendar-group label:has-text("Work team") input');
    await workToggle.uncheck();
    assert.equal(await page.locator('.cal-chip:has-text("Work event")').count(),0);
    await page.waitForSelector('.cal-chip:has-text("Home event")');
    await workToggle.check();
    await page.click('.cal-toolbar button:has-text("Week")');
    await page.waitForSelector('.cal-week-event:has-text("Work event")');
    await page.click('.cal-toolbar button:has-text("Agenda")');
    await page.waitForSelector('.agenda-event:has-text("Home event")');
    await page.waitForSelector('.agenda-event:has-text("Work event")');
    await page.click('.cal-toolbar button:has-text("Month")');
    await page.evaluate(base=>accountSocket.onmessage({data:JSON.stringify({
      base,space:'t1team',calendar:{type:'calendar',id:'e1',row:{event_id:'e1',space_id:'t1team',
        title:'Updated work',start_ms:Date.now(),end_ms:Date.now()+3600000}}
    })}),second);
    await page.waitForSelector('.cal-chip:has-text("Updated work")');
    await page.waitForSelector('.cal-chip:has-text("Home event")');
    assert.equal(calendarQueries,1);
    await page.locator('.cal-chip:has-text("Updated work")').first().click();
    assert.equal(await page.inputValue('#ceSpace'),second+'|t1team');
    await page.click('#modalBody button:has-text("Save Event")');
    await workChip.waitFor();
    assert(writes.includes('POST '+second+'/api/spaces/t1team/calendar'));
    await workChip.click();
    await page.click('#deleteEvent');
    const deleted = page.waitForRequest(r=>r.method()==='DELETE' && r.url().endsWith(second+'/api/spaces/t1team/calendar/e1'));
    await page.click('#modalBody button:has-text("Delete Event")');
    await deleted;
    await page.waitForFunction(()=>document.getElementById('modalBackdrop').classList.contains('hidden'));
    assert(writes.includes('DELETE '+second+'/api/spaces/t1team/calendar/e1'));
    // With only the other account's team enabled, new events should default there.
    for (const toggle of await page.locator('.calendar-group label:not(:has-text("Work team")) input').all()) {
      await toggle.uncheck();
    }
    await page.click('.cal-toolbar button:has-text("New Event")');
    assert.equal(await page.inputValue('#ceSpace'),second+'|t1team');
    await page.fill('#ceTitle','New work event');
    const created = page.waitForRequest(r=>r.method()==='POST' && r.url().endsWith(second+'/api/spaces/t1team/calendar'));
    await page.click('#modalBody button:has-text("Save Event")');
    const data = (await created).postDataJSON();
    assert.equal(data.event_id,null);
    assert.equal(data.title,'New work event');
    assert(!writes.some(w=>w.includes(' /api/spaces/t1team/calendar')));
    await page.waitForSelector('#modalBackdrop.hidden',{state:'attached'});
    await workChip.click();
    await page.waitForSelector('#ceTitle');
    workLocked = true;
    await page.evaluate(()=>refreshAccounts());
    await page.waitForSelector('#accountList:has-text("Locked")');
    assert.equal(await page.locator('.account-item:has-text("Locked")').textContent().then(t=>/Server v|Offline|Connected|unknown|unavailable/.test(t)), false);
    assert.equal(await page.locator('#ceTitle, .cal-chip:has-text("Work event")').count(),0);
    workLocked = false;
    await page.evaluate(()=>refreshAccounts());
    await workChip.waitFor();
    await page.click('[data-tab=search]');
    await page.fill('#accountPanel input','result');
    await page.press('#accountPanel input','Enter');
    await page.waitForSelector('#accountPanel:has-text("Home result")');
    await page.waitForSelector('#accountPanel:has-text("Work result")');
    scoped.length = 0;
    await page.click('.workspace-link:has-text("Work team")');
    await page.waitForURL('**'+second+'/#/t1team/chat/general');
    await page.waitForSelector('#accountIndicator:has-text("work.example")');
    await page.waitForSelector('#chatIn');
    await page.waitForSelector('.workspace-group:has-text("Work") small:has-text("Offline")');
    await page.waitForSelector('#accountLink:has-text("Offline")');
    assert.equal(await page.locator('#serverVersion').count(), 0);
    assert(scoped.includes(second+'/api/me'));
    assert(scoped.every(p=>p.startsWith(second+'/api/')),JSON.stringify(scoped));
    assert((await page.evaluate(()=>gitCloneUrlFor('repo'))).includes(second+'/git/t1team/'));
    assert.equal(await page.evaluate(()=>state.me.user_id),'u1work');
    console.log('Account navigation, background alert, unified search, agenda and scoped requests passed');
    await page.click('#adminNav');
    const activeRow = page.locator('tr:has-text("active-invit")');
    await activeRow.getByRole('button',{name:'Delete',exact:true}).click();
    await page.click('#modalBody button:has-text("Cancel")');
    assert.equal(invites.length,3);
    await activeRow.getByRole('button',{name:'Delete',exact:true}).click();
    await page.click('#modalBody button:has-text("Delete invite")');
    await activeRow.waitFor({state:'detached'});
    await page.click('#content button:has-text("Delete expired invites")');
    await page.click('#modalBody button:has-text("Delete expired invites")');
    await page.locator('tr:has-text("expired-invi")').waitFor({state:'detached'});
    await page.waitForSelector('tr:has-text("disabled-inv")');
    assert.deepEqual(writes.filter(w=>w.includes('/admin/invites/')),[
      'DELETE '+second+'/api/admin/invites/by-id/active-invite',
      'DELETE '+second+'/api/admin/invites/bulk/expired'
    ]);
    console.log('Invite deletion, cancellation and account-scoped cleanup passed');
    multiple = false;
    mode = true;
    await page.goto('http://localhost:8050/');
    await page.click('[data-mode=pair]');
    await page.click('#qrCamera');
    await page.waitForSelector('#qrJoin button', {
      timeout: 6000
    });
    assert(camera);
    assert(await page.evaluate(() => document.querySelector('#qrVideo').srcObject === null));
    assert.equal(await page.inputValue('#uid'), 'u1me');
    console.log("camera capture, release, autofill passed");
    assert.equal(errors.length, 0);
  } finally {
    await browser.close();
  }
})();
