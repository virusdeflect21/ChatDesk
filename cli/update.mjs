import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync } from 'node:fs';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { delimiter, dirname, isAbsolute, join } from 'node:path';

const repository = 'virusdeflect21/ChatDesk';
const metadata = `https://api.github.com/repos/${repository}/releases/latest`;
const downloadHosts = new Set(['github.com', 'release-assets.githubusercontent.com', 'objects.githubusercontent.com']);
const maxPackage = 4 * 1024 * 1024;

function version(text) {
    if (typeof text !== 'string' || !/^(0|[1-9]\d{0,9})\.(0|[1-9]\d{0,9})\.(0|[1-9]\d{0,9})$/.test(text)) {
        throw new Error('Invalid ChatDesk release version.');
    }
    return text.split('.').map(Number);
}

export function selectUpdate(release, current) {
    if (release.draft !== false || release.prerelease !== false || !release.tag_name?.startsWith('v')) {
        throw new Error('GitHub did not return a stable ChatDesk release.');
    }
    const latest = release.tag_name.slice(1);
    const installed = version(current);
    const order = version(latest).map((part, index) => part - installed[index]).find(part => part !== 0) ?? 0;
    if (order <= 0) return null;
    const name = `chatdesk-cli-${latest}.tgz`;
    const asset = release.assets?.find(asset => asset.name === name && asset.state === 'uploaded');
    const url = `https://github.com/${repository}/releases/download/v${latest}/${name}`;
    if (!asset || asset.browser_download_url !== url || !/^sha256:[a-f0-9]{64}$/i.test(asset.digest ?? '') ||
        !Number.isSafeInteger(asset.size) || asset.size < 1 || asset.size > maxPackage) {
        throw new Error('The verified CLI package is not available yet. Check again shortly.');
    }
    return { latest, name, url, digest: asset.digest.slice(7).toLowerCase(), size: asset.size };
}

async function fetchBytes(url, limit, hosts) {
    const signal = AbortSignal.timeout(45_000);
    for (let redirect = 0; redirect <= 4; redirect++) {
        const parsed = new URL(url);
        if (parsed.protocol !== 'https:' || !hosts.has(parsed.hostname) || parsed.port ||
            parsed.username || parsed.password) throw new Error('Unexpected ChatDesk download host.');
        const response = await fetch(parsed, { signal, redirect: 'manual',
            headers: { 'User-Agent': 'chatdesk-cli', Accept: 'application/vnd.github+json, application/octet-stream' } });
        if ([301, 302, 303, 307, 308].includes(response.status)) {
            await response.body?.cancel();
            const location = response.headers.get('location');
            if (!location) throw new Error('Missing download redirect.');
            url = new URL(location, parsed).href;
            continue;
        }
        if (!response.ok || !response.body) throw new Error(`GitHub update request returned HTTP ${response.status}.`);
        const chunks = [];
        let size = 0;
        const reader = response.body.getReader();
        try {
            for (;;) {
                const { done, value } = await reader.read();
                if (done) return Buffer.concat(chunks, size);
                size += value.length;
                if (size > limit) throw new Error('The GitHub update exceeded the expected size.');
                chunks.push(value);
            }
        } finally {
            await reader.cancel();
        }
    }
    throw new Error('Too many GitHub download redirects.');
}

export function verifyPackage(bytes, asset) {
    if (bytes.length !== asset.size || createHash('sha256').update(bytes).digest('hex') !== asset.digest) {
        throw new Error('The downloaded npm package did not match GitHub’s checksum.');
    }
}

function installNpm(path) {
    const args = ['install', '--global', '--ignore-scripts', '--no-audit', '--no-fund', path];
    let command = 'npm';
    if (process.platform === 'win32') {
        const locations = [dirname(process.execPath), ...(process.env.PATH ?? '').split(delimiter)];
        const npm = locations.filter(isAbsolute).map(folder => join(folder, 'node_modules', 'npm', 'bin', 'npm-cli.js'))
            .find(existsSync);
        if (!npm) throw new Error('Could not locate npm. Use npm install -g with the URL from update --check.');
        command = process.execPath;
        args.unshift(npm);
    }
    const result = spawnSync(command, args, { stdio: ['ignore', 2, 2], windowsHide: true });
    if (result.error || result.status !== 0) {
        throw new Error('npm could not install the update. Check that your global npm directory is writable.');
    }
}

export async function updateCli(current, checkOnly) {
    const body = await fetchBytes(metadata, 1024 * 1024, new Set(['api.github.com']));
    const asset = selectUpdate(JSON.parse(body.toString('utf8')), current);
    if (!asset) return { current, updateAvailable: false };
    if (checkOnly) return { current, updateAvailable: true, latest: asset.latest, url: asset.url };
    const bytes = await fetchBytes(asset.url, asset.size, downloadHosts);
    verifyPackage(bytes, asset);
    const folder = await mkdtemp(join(tmpdir(), 'chatdesk-cli-update-'));
    try {
        const path = join(folder, asset.name);
        await writeFile(path, bytes, { flag: 'wx', mode: 0o600 });
        installNpm(path);
    } finally {
        await rm(folder, { recursive: true, force: true }).catch(() => {});
    }
    return { previous: current, installed: asset.latest, scope: 'global' };
}
