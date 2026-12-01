function chatCli(command, space, message, deadline, photo) {
    'use strict';
    const fail = error => ({ error });
    if (location.origin !== 'https://chat.google.com') {
        return fail('Sign in to Google Chat in the desktop app first.');
    }
    const visible = node => node.getClientRects().length > 0;
    const conversation = url => {
        const target = new URL(url, location.href);
        if (target.origin !== location.origin) return null;
        return target.pathname.match(/^\/(?:chat\/)?(?:u\/\d+\/)?$/)
            ? target.hash.match(/^#chat\/(dm|space)\/([\w-]+)(?:\/|$)/)
            : null;
    };
    const current = conversation(location.href);
    const links = new Map();
    for (const anchor of document.querySelectorAll('a[href*="#chat/"]')) {
        const target = conversation(anchor.href);
        if (target && visible(anchor) && !links.has(target[2])) {
            links.set(target[2], { anchor, id: target[2], kind: target[1],
                name: (anchor.getAttribute('aria-label') || anchor.textContent).trim().slice(0, 160) });
        }
    }
    if (command === 'status') return { connected: true, conversation: current?.[2] ?? null, listed: links.size };
    if (command === 'list') {
        if (!links.size) return fail('No conversation links are available. Wait for Chat or open the Chats sidebar.');
        return { conversations: [...links.values()].slice(0, 100).map(({ id, kind, name }) => ({ id, kind, name })) };
    }
    if (command === 'open') {
        if (!links.has(space)) return fail('Conversation is unavailable in the sidebar. Run list first.');
        links.get(space).anchor.click();
        return { opening: space };
    }
    if (!current) return fail('Open a conversation first.');
    if (command === 'read') {
        const nodes = [...document.querySelectorAll('[data-message-id], [data-msg-id]')].filter(visible);
        const messages = new Map();
        for (const node of nodes) {
            const id = node.getAttribute('data-message-id') || node.getAttribute('data-msg-id');
            const text = (node.innerText || '').trim();
            if (id && text && !messages.has(id)) messages.set(id, text.slice(0, 2000));
        }
        if (!messages.size) return fail('No rendered messages were found. The conversation may be empty or the Chat layout may have changed.');
        return { conversation: current[2], messages: [...messages].slice(-30).map(([id, text]) => ({ id, text })) };
    }
    if (current[2] !== space) return fail('The active conversation differs from the requested ID.');
    if (Date.now() > deadline) return fail('The request expired.');
    const compose = [...document.querySelectorAll('[contenteditable="true"][role="textbox"]')].filter(visible);
    const buttons = [...document.querySelectorAll('button[aria-label], [role="button"][aria-label]')].filter(node =>
        visible(node) && /^(send(?: message)?|надіслати(?: повідомлення)?)$/i.test(node.getAttribute('aria-label').trim()));
    if (compose.length !== 1 || buttons.length !== 1) {
        return fail('Cannot identify one empty composer and its Send button. Check the conversation in ChatDesk.');
    }
    const box = compose[0], button = buttons[0];
    let container = box.parentElement;
    while (container && !container.contains(button)) container = container.parentElement;
    if (!container || container === document.body || container === document.documentElement
        || container.matches('main, [role="main"]')) return fail('Send button could not be matched to the composer.');
    if (command.startsWith('photo-')) {
        const marker = Symbol.for('ChatDesk.photoDraft');
        if (command === 'photo-paste') {
            if (box.textContent.trim() || (!button.disabled && button.getAttribute('aria-disabled') !== 'true')) {
                return fail('Clear the existing draft before pasting a photo.');
            }
            try {
                const bytes = Uint8Array.from(atob(photo.bytes), byte => byte.charCodeAt(0));
                const clipboardData = new DataTransfer();
                clipboardData.items.add(new File([bytes], message, { type: photo.type }));
                box.focus();
                if (conversation(location.href)?.[2] !== space || Date.now() > deadline) {
                    return fail('The photo paste expired or Chat changed.');
                }
                box.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
                globalThis[marker] = { space, name: message, url: location.href };
                return { photoPasteDispatched: message, conversation: space };
            } catch {
                return fail('This system webview could not paste the image. Try the Upload file button in ChatDesk.');
            }
        }
        const selected = globalThis[marker];
        if (!selected || selected.space !== space || selected.name !== message || selected.url !== location.href) {
            return fail('Paste this photo in the active conversation first.');
        }
        const preview = [...container.querySelectorAll('img')].filter(image =>
            visible(image) && ['alt', 'title', 'aria-label'].some(attr => image.getAttribute(attr) === message));
        if (preview.length !== 1 || box.textContent.trim() ||
            button.disabled || button.getAttribute('aria-disabled') === 'true') {
            return fail('Could not verify one ready photo preview and an empty composer. Review the draft in ChatDesk.');
        }
        if (location.href !== selected.url || Date.now() > deadline) return fail('The photo send expired or Chat changed.');
        delete globalThis[marker];
        button.click();
        return { submitted: space, photo: message, deliveryConfirmed: false };
    }
    if (command.startsWith('drive-')) {
        // Track a single selection in this document and conversation. A reload or
        // conversation change requires a fresh search.
        const marker = Symbol.for('ChatDesk.driveDraft');
        const selected = globalThis[marker];
        const exact = (node, value) => (node.getAttribute('aria-label') || '').trim() === value
            || (node.textContent || '').trim() === value;
        const fileGroup = value => /^(files|файли)$/i.test((value || '').trim());
        const sameDraft = selected && selected.space === space && selected.name === message && selected.url === location.href;
        if (command === 'drive-search') {
            if (box.textContent.trim() || !button.disabled && button.getAttribute('aria-disabled') !== 'true') {
                return fail('Clear the existing Chat draft before starting a Drive search.');
            }
            box.focus();
            const query = '@' + message;
            if (!document.execCommand('insertText', false, query) || box.textContent !== query) {
                return fail('Chat did not accept the Drive search. Check the draft in ChatDesk.');
            }
            globalThis[marker] = { space, name: message, url: location.href, phase: 'search' };
            return { searchingDrive: message, conversation: space };
        }
        if (!sameDraft) return fail('Start a Drive search for this file in the active conversation first.');
        if (command === 'drive-pick') {
            if (selected.phase !== 'search' || box.textContent !== '@' + message) {
                return fail('The Drive search draft has changed.');
            }
            const matches = [...document.querySelectorAll('[role="option"]')].filter(option => {
                if (!visible(option) || option.getAttribute('aria-disabled') === 'true') return false;
                const group = option.closest('[role="group"]');
                const list = option.closest('[role="listbox"]');
                const section = group || list;
                if (!section) return false;
                const heading = document.getElementById(section.getAttribute('aria-labelledby') || '');
                if (!fileGroup(section.getAttribute('aria-label')) && !fileGroup(heading?.textContent)) return false;
                return exact(option, message) || [...option.querySelectorAll('[title], [aria-label], span')]
                    .some(node => visible(node) && (exact(node, message) || node.getAttribute('title') === message));
            });
            if (matches.length !== 1) {
                return fail('Chat did not show one exact match under Files. Wait for suggestions or select the file in ChatDesk.');
            }
            selected.phase = 'picked';
            matches[0].click();
            return { selectedDriveFile: message, conversation: space };
        }
        if (selected.phase !== 'picked') return fail('Select the matching Drive file before sending.');
        const chips = [...box.querySelectorAll('[contenteditable="false"], a[href]')].filter(node =>
            visible(node) && (exact(node, message) || node.getAttribute('title') === message));
        if (!chips.length || box.textContent.trim() !== message) {
            return fail('Could not verify a Drive attachment as the only composer content. Review the draft in ChatDesk.');
        }
        if (button.disabled || button.getAttribute('aria-disabled') === 'true') {
            return fail('Chat has not enabled Send for this Drive attachment.');
        }
        if (location.href !== selected.url || Date.now() > deadline) return fail('The Drive send expired or Chat changed.');
        delete globalThis[marker];
        button.click();
        return { submitted: space, driveFile: message, deliveryConfirmed: false,
            notice: 'If Google Chat asks about access, review the prompt in ChatDesk.' };
    }
    if (button.disabled || button.getAttribute('aria-disabled') === 'true') {
        delete globalThis[Symbol.for('ChatDesk.photoDraft')];
        delete globalThis[Symbol.for('ChatDesk.driveDraft')];
    }
    if (box.textContent.trim() || globalThis[Symbol.for('ChatDesk.photoDraft')]?.url === location.href
        || globalThis[Symbol.for('ChatDesk.driveDraft')]?.url === location.href) return fail('Cannot identify one empty composer and its Send button. Check the conversation in ChatDesk.');
    box.focus();
    if (!document.execCommand('insertText', false, message) || box.textContent !== message) {
        return fail('The composer did not accept the message. Check ChatDesk before retrying.');
    }
    if (button.disabled || button.getAttribute('aria-disabled') === 'true') {
        return fail('Chat did not enable Send. The message may remain as a draft.');
    }
    if (conversation(location.href)?.[2] !== space || Date.now() > deadline) {
        return fail('Chat changed or the request expired. The message may remain as a draft.');
    }
    button.click();
    return { submitted: space, deliveryConfirmed: false };
}
