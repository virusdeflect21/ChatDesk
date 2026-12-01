#!/usr/bin/env node
import { readFile } from 'node:fs/promises';
import { createConnection } from 'node:net';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';

const help = `ChatDesk CLI

Start ChatDesk, sign in, then enable CLI access in ChatDesk Settings.
Close the ChatDesk window to the tray to work in the background.

  chatdesk-cli status
  chatdesk-cli list
  chatdesk-cli open CONVERSATION_ID
  chatdesk-cli read
  chatdesk-cli send CONVERSATION_ID --message "Text" --yes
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

async function main() {
    const { positionals: [command, space, ...extra], values } = parseArgs({
        allowPositionals: true,
        options: { help: { type: 'boolean', short: 'h' }, version: { type: 'boolean', short: 'v' },
            message: { type: 'string', short: 'm' }, yes: { type: 'boolean' } },
    });
    if (values.version) {
        const pkg = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8'));
        console.log(pkg.version);
        return;
    }
    if (!command || values.help || command === 'help') { console.log(help); return; }
    const needsSpace = command === 'open' || command === 'send';
    if (!['status', 'list', 'open', 'read', 'send'].includes(command) || extra.length ||
        (needsSpace ? !/^[\w-]{1,128}$/.test(space || '') : space !== undefined)) {
        throw new Error('Invalid command or conversation ID. Run chatdesk-cli --help.');
    }
    if (command === 'send') {
        if (!values.yes || !values.message?.trim() || Buffer.byteLength(values.message) > 4000 || /[\r\n\0]/.test(values.message)) {
            throw new Error('Use --yes and provide one line of text with --message (up to 4,000 UTF-8 bytes).');
        }
    } else if (values.yes || values.message !== undefined) {
        throw new Error('--message and --yes are only for send.');
    }
    const result = await callDesktop({ command, space, message: values.message, confirm: values.yes });
    if (result.error) throw new Error(result.error);
    console.log(JSON.stringify(result, null, 2));
}

main().catch(error => {
    console.error(JSON.stringify({ error: error.message }));
    process.exitCode = 1;
});
