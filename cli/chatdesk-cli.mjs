#!/usr/bin/env node
import { open, readFile } from 'node:fs/promises';
import { createConnection } from 'node:net';
import { homedir } from 'node:os';
import { basename, extname, join } from 'node:path';
import { parseArgs } from 'node:util';

const help = `ChatDesk CLI

Start ChatDesk, sign in, then enable CLI access in ChatDesk Settings.
Close the ChatDesk window to the tray to work in the background.

  chatdesk-cli status
  chatdesk-cli list
  chatdesk-cli open CONVERSATION_ID
  chatdesk-cli read
  chatdesk-cli send CONVERSATION_ID --message "Text" --yes
  chatdesk-cli drive-search CONVERSATION_ID --name "Exact filename" --yes
  chatdesk-cli drive-pick CONVERSATION_ID --name "Exact filename" --yes
  chatdesk-cli drive-send CONVERSATION_ID --name "Exact filename" --yes
  chatdesk-cli photo-paste CONVERSATION_ID --file PHOTO --yes
  chatdesk-cli photo-send CONVERSATION_ID --name "Exact filename" --yes
  chatdesk-cli update --check
  chatdesk-cli update
  chatdesk-cli --help
  chatdesk-cli --version

Commands print JSON. Check status after opening a conversation.
Sending requires an empty composer in the requested conversation.
`;

function dataDirectory() {
    if (process.platform === 'win32') return join(process.env.LOCALAPPDATA || join(homedir(), 'AppData', 'Local'), 'ChatDeskWeb');
    if (process.platform === 'darwin') return join(homedir(), 'Library', 'Application Support', 'ChatDeskWeb');
    return join(process.env.XDG_CONFIG_HOME || join(homedir(), '.config'), 'ChatDeskWeb');
}

async function callDesktop(command) {
    let token;
    try { token = (await readFile(join(dataDirectory(), 'cli-token'), 'utf8')).trim(); }
    catch { throw new Error('Start ChatDesk v0.3.0 or later to initialize the desktop bridge.'); }
    if (!/^[a-f0-9]{64}$/.test(token)) throw new Error('Invalid desktop bridge token. Restart ChatDesk.');
    return new Promise((resolve, reject) => {
        const socket = createConnection({ host: '127.0.0.1', port: 39147 });
        let response = '';
        socket.setEncoding('utf8');
        socket.setTimeout(6500, () => socket.destroy(new Error('ChatDesk timed out. Check Chat before retrying a send.')));
        socket.once('connect', () => socket.write(JSON.stringify({ ...command, token }) + '\n'));
        socket.on('data', chunk => {
            response += chunk;
            if (response.length > 256_000) socket.destroy(new Error('ChatDesk returned too much data.'));
        });
        socket.once('end', () => {
            try { resolve(JSON.parse(response)); }
            catch { reject(new Error('ChatDesk returned an invalid response.')); }
        });
        socket.once('error', error => reject(error.code === 'ECONNREFUSED'
            ? new Error('Start the ChatDesk desktop app first.') : error));
    });
}

async function photoPayload(path) {
    const limit = 4 * 1024 * 1024;
    const type = { '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.gif': 'image/gif', '.webp': 'image/webp' }[extname(path).toLowerCase()];
    const name = basename(path);
    if (!type || Buffer.byteLength(name) > 255 || /[\r\n\0]/.test(name)) {
        throw new Error('Use a PNG, JPEG, GIF, or WebP filename with no line breaks.');
    }
    const file = await open(path, 'r');
    try {
        const info = await file.stat();
        if (!info.isFile() || info.size === 0 || info.size > limit) throw new Error('Use a nonempty photo up to 4 MiB.');
        const buffer = Buffer.alloc(info.size + 1);
        let read = 0;
        while (read < buffer.length) {
            const { bytesRead } = await file.read(buffer, read, buffer.length - read);
            if (!bytesRead) break;
            read += bytesRead;
        }
        if (read !== info.size) throw new Error('Photo size changed while reading. Try again.');
        return { name, type, bytes: buffer.subarray(0, read).toString('base64') };
    } finally {
        await file.close();
    }
}

async function main() {
    const { positionals: [command, space, ...extra], values } = parseArgs({
        allowPositionals: true,
        options: { help: { type: 'boolean', short: 'h' }, version: { type: 'boolean', short: 'v' },
            message: { type: 'string', short: 'm' }, name: { type: 'string' }, file: { type: 'string' }, check: { type: 'boolean' }, yes: { type: 'boolean' } },
    });
    if (values.version || command === 'update') {
        const pkg = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8'));
        if (values.version) {
            console.log(pkg.version);
            return;
        }
        if (values.help) { console.log(help); return; }
        if (space || extra.length || values.message !== undefined || values.name !== undefined ||
            values.file !== undefined || values.yes !== undefined) throw new Error('Run chatdesk-cli update or update --check.');
        const { updateCli } = await import('./update.mjs');
        console.log(JSON.stringify(await updateCli(pkg.version, values.check), null, 2));
        return;
    }
    if (!command || values.help || command === 'help') { console.log(help); return; }
    if (values.check !== undefined) throw new Error('--check is only for update.');
    const named = ['drive-search', 'drive-pick', 'drive-send', 'photo-send'].includes(command);
    const paste = command === 'photo-paste';
    const needsSpace = named || paste || command === 'open' || command === 'send';
    if ((!named && !paste && !['status', 'list', 'open', 'read', 'send'].includes(command)) || extra.length ||
        (needsSpace ? !/^[\w-]{1,128}$/.test(space || '') : space !== undefined)) {
        throw new Error('Invalid command or conversation ID. Run chatdesk-cli --help.');
    }
    if (!paste && values.file !== undefined) throw new Error('--file is only for photo-paste.');
    if (paste) {
        if (!values.yes || !values.file || values.name !== undefined || values.message !== undefined) {
            throw new Error('Photo paste requires --file and --yes.');
        }
    } else if (named) {
        if (!values.yes || !values.name?.trim() || Buffer.byteLength(values.name) > 255 || /[\r\n\0]/.test(values.name) || values.message !== undefined) {
            throw new Error('This command requires --name with the exact filename and --yes.');
        }
    } else if (command === 'send') {
        if (values.name !== undefined || !values.yes || !values.message?.trim() || Buffer.byteLength(values.message) > 4000 || /[\r\n\0]/.test(values.message)) {
            throw new Error('Use --yes and provide one line of text with --message (up to 4,000 UTF-8 bytes).');
        }
    } else if (values.yes || values.message !== undefined || values.name !== undefined) {
        throw new Error('--message, --name and --yes require a send or Drive command.');
    }
    const photo = paste ? await photoPayload(values.file) : undefined;
    const result = await callDesktop({ command, space, message: photo?.name ?? values.name ?? values.message,
        confirm: values.yes, photo });
    if (result.error) throw new Error(result.error);
    console.log(JSON.stringify(result, null, 2));
}

main().catch(error => {
    console.error(JSON.stringify({ error: error.message }));
    process.exitCode = 1;
});
