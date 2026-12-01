import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

const script = readFileSync(new URL('../src/chat_cli.js', import.meta.url), 'utf8');
const location = { origin: 'https://chat.google.com', href: 'https://chat.google.com/chat/u/0/#chat/dm/test123' };
const visible = () => [1];

function fixture() {
    let clicks = 0;
    const box = { textContent: '', getClientRects: visible, focus() {}, parentElement: null };
    const button = {
        getClientRects: visible, getAttribute: key => key === 'aria-label' ? 'Send message' : null,
        click() { clicks++; },
    };
    const link = { href: location.href, textContent: 'Example DM', getClientRects: visible,
        getAttribute: () => null, click() { clicks++; } };
    box.parentElement = { contains: node => node === button, matches: () => false };
    const root = { querySelectorAll(selector) {
        if (selector.startsWith('a[')) return [link];
        if (selector.startsWith('[contenteditable')) return [box];
        if (selector.startsWith('button')) return [button];
        if (selector.startsWith('[data-message-id]')) {
            return [{ getClientRects: visible, getAttribute: () => 'm1', innerText: 'Hello' }];
        }
        throw new Error(selector);
    }, execCommand(name, _, text) {
        assert.equal(name, 'insertText');
        box.textContent = text;
        return true;
    } };
    const run = (cmd, id = '', text = '', deadline = Date.now() + 2000, page = location) =>
        runInNewContext(`(${script})(...args)`, { args: [cmd, id, text, deadline], document: root, URL, location: page });
    return { run, box, clicks: () => clicks };
}

test('lists, opens, and reads the signed-in page without the Google Chat API', () => {
    const { run, clicks } = fixture();
    assert.equal(run('status').conversation, 'test123');
    assert.equal(run('list').conversations[0].name, 'Example DM');
    assert.equal(run('open', 'test123').opening, 'test123');
    assert.equal(clicks(), 1);
    assert.equal(run('read').messages[0].text, 'Hello');
});

test('send validates origin, active ID, deadline, and drafts', () => {
    const { run, box, clicks } = fixture();
    assert.match(run('send', 'test123', 'Example', Date.now() + 2000, { origin: 'https://example.org' }).error, /Sign in/);
    assert.match(run('send', 'wrong', 'Example').error, /differs/);
    assert.match(run('send', 'test123', 'Example', 0).error, /expired/);
    box.textContent = 'Existing draft';
    assert.match(run('send', 'test123', 'Example').error, /empty composer/);
    assert.equal(box.textContent, 'Existing draft');
    assert.equal(clicks(), 0);
    box.textContent = '';
    assert.equal(run('send', 'test123', 'Example').submitted, 'test123');
    assert.equal(clicks(), 1);
});

test('CLI parsing requires explicit confirmation before it contacts the app', () => {
    const result = spawnSync(process.execPath, ['cli/chatdesk-cli.mjs', 'send', 'test123', '--message', 'hello'], { encoding: 'utf8' });
    assert.equal(result.status, 1);
    assert.match(JSON.parse(result.stderr).error, /--yes/);
});
