import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { test } from 'node:test';
import { selectUpdate, verifyPackage } from './update.mjs';

const payload = Buffer.from('package bytes');
const digest = createHash('sha256').update(payload).digest('hex');
const data = () => ({
    draft: false, prerelease: false, tag_name: 'v0.3.10',
    assets: [{ name: 'chatdesk-cli-0.3.10.tgz', state: 'uploaded', size: payload.length, digest: 'sha256:' + digest,
        browser_download_url: 'https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.10/chatdesk-cli-0.3.10.tgz' }],
});

test('only newer stable packages with the exact GitHub URL are eligible', () => {
    assert.equal(selectUpdate(data(), '0.3.9').latest, '0.3.10');
    assert.equal(selectUpdate(data(), '0.4.0'), null);
    assert.equal(selectUpdate(data(), '0.3.10'), null);
    assert.throws(() => selectUpdate({ ...data(), prerelease: true }, '0.3.9'), /stable/);
    const unexpected = data();
    unexpected.assets[0].browser_download_url = 'https://example.com/cli.tgz';
    assert.throws(() => selectUpdate(unexpected, '0.3.9'), /not available/);
});

test('package must match both the GitHub size and digest', () => {
    const asset = selectUpdate(data(), '0.3.9');
    verifyPackage(payload, asset);
    assert.throws(() => verifyPackage(Buffer.from('Package bytes'), asset), /checksum/);
    assert.throws(() => verifyPackage(Buffer.from('package'), asset), /checksum/);
});
