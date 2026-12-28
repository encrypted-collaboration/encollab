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
        constructor() {
          window.sock = this;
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
    let camera = false,
      mode = false;
    await page.route('**/*', async r => {
      const req = r.request(),
        u = new URL(req.url()),
        p = u.pathname;
      if (p === '/') return r.fulfill({
        path: 'web/' + (mode ? 'onboarding' : 'index') + '.html'
      });
      if (p.startsWith('/assets/')) return r.fulfill({
        path: 'web/' + p.slice(8)
      });
      let json = [];
      if (p === '/api/me') json = {
        user_id: 'u1me',
        display_name: 'Me',
        server_role: 'owner'
      };
      if (p === '/api/teams') json = [{
        team_id: 't1team',
        name: 'Team'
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
    await page.waitForSelector('#chatIn');
    await page.fill('#chatIn', 'Hi @bo');
    await page.waitForSelector('#refAcPopup .active');
    await page.press('#chatIn', 'Enter');
    assert((await page.inputValue('#chatIn')).includes('user:u1bob'));
    await page.click('.dm-row.dm-unread');
    await page.waitForSelector('#msg-dm-1');
    assert.equal(await page.locator('.dm-unread').count(), 0);
    assert.equal(await page.inputValue('#chatIn'), '');
    await page.fill('#chatIn', 'Hi Bob');
    await page.press('#chatIn', 'Enter');
    await page.waitForSelector('#msg-dm-2');
    await page.hover('#msg-dm-1');
    await page.click('#msg-dm-1 [data-chat-action=react]');
    await page.waitForSelector('.react-pill.mine');
    profile.text = "Online";
    profile.name = await page.evaluate(() => document.createElement('canvas').toDataURL('image/jpeg'));
    await page.evaluate(() => sock.onmessage({
      data: JSON.stringify({
        kind: 'profile_changed',
        space_id: 'u1bob'
      })
    }));
    await page.waitForFunction(() => document.querySelector('#dmStatus').textContent === 'Online');
    await page.waitForSelector('#directList [data-profile="u1bob"] canvas');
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
    await page.evaluate(() => sock.onmessage({
      data: JSON.stringify({
        kind: 'chat_message',
        space_id: 'u1me',
        payload: JSON.stringify({
          direct_peer: 'u1bob',
          channel_id: 'dm-u1bob',
          message_id: 'dm-4',
          author_id: 'u1bob',
          snippet: 'new'
        })
      })
    }));
    await page.waitForSelector('.dm-unread');
    await page.click('#chatNotifPopup');
    await page.waitForSelector('#msg-dm-1');
    console.log("DM, alert, unread, draft isolation, profile status, reactions, mentions passed");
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
