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

test('Drive workflow selects a single exact file from Files and sends a verified chip once', () => {
    let clicks = 0;
    const name = 'Plan.pdf';
    const button = { disabled: true, getClientRects: visible, getAttribute: key => key === 'aria-label' ? 'Send' : null,
        click() { clicks++; } };
    const group = { getAttribute: key => key === 'aria-label' ? 'Files' : null };
    const chip = { textContent: name, getAttribute: () => null, getClientRects: visible };
    const box = { textContent: '', focus() {}, getClientRects: visible,
        querySelectorAll: () => button.disabled ? [] : [chip],
        parentElement: { contains: node => node === button, matches: () => false } };
    const option = { textContent: name, getAttribute: () => null, getClientRects: visible,
        closest: selector => selector === '[role="group"]' ? group : null,
        click() { box.textContent = name; button.disabled = false; } };
    let options = [option, option];
    const document = {
        getElementById: () => null,
        querySelectorAll(selector) {
            if (selector.startsWith('a[')) return [];
            if (selector.startsWith('[contenteditable')) return [box];
            if (selector.startsWith('button')) return [button];
            if (selector === '[role="option"]') return options;
            throw new Error(selector);
        },
        execCommand(_, __, text) { box.textContent = text; return true; },
    };
    const sandbox = { URL, location, document };
    const fn = runInNewContext(`(${script})`, sandbox);
    const call = command => fn(command, 'test123', name, Date.now() + 5000);
    assert.match(call('drive-send').error, /Start a Drive search/);
    assert.equal(call('drive-search').searchingDrive, name);
    assert.match(call('drive-pick').error, /one exact match/);
    options = [option];
    assert.equal(call('drive-pick').selectedDriveFile, name);
    assert.equal(call('drive-send').submitted, 'test123');
    assert.match(call('drive-send').error, /Start a Drive search/);
    assert.equal(clicks, 1);
});

test('photo paste checks the destination and waits for a matching preview before sending', () => {
    let pasted = null, clicks = 0, preview = null;
    const button = { get disabled() { return !preview; }, getClientRects: visible,
        getAttribute: key => key === 'aria-label' ? 'Send' : null, click() { clicks++; } };
    const container = { contains: node => node === button, matches: () => false,
        querySelectorAll: () => preview ? [preview] : [] };
    const box = { parentElement: container, textContent: '', getClientRects: visible,
        focus() {}, dispatchEvent(event) { pasted = event; } };
    const document = { querySelectorAll: selector => selector.startsWith('a[') ? []
        : selector.startsWith('button') ? [button] : [box] };
    class DataTransfer { items = []; constructor() { this.items.add = value => this.items.push(value); } }
    class ClipboardEvent { constructor(type, options) { Object.assign(this, { type, ...options }); } }
    const fn = runInNewContext(`(${script})`, { URL, location, document, atob, File, DataTransfer, ClipboardEvent });
    const photo = { type: 'image/png', bytes: 'iVBORw==' };
    const call = (command, id = 'test123') => fn(command, id, 'photo.png', Date.now() + 5000, photo);
    assert.match(call('photo-paste', 'wrong').error, /differs/);
    assert.equal(pasted, null);
    assert.equal(call('photo-paste').photoPasteDispatched, 'photo.png');
    assert.equal(pasted.type, 'paste');
    assert.equal(pasted.clipboardData.items[0].type, 'image/png');
    assert.match(call('photo-send').error, /ready photo preview/);
    preview = { getAttribute: attr => attr === 'alt' ? 'photo.png' : null, getClientRects: visible };
    assert.equal(call('photo-send').submitted, 'test123');
    assert.match(call('photo-send').error, /Paste this photo/);
    assert.equal(clicks, 1);
});
