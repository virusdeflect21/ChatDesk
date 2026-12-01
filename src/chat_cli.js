function chatCli(command, space, message, deadline) {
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
    if (Date.now() > deadline) return fail('The send request expired.');
    const compose = [...document.querySelectorAll('[contenteditable="true"][role="textbox"]')].filter(visible);
    const buttons = [...document.querySelectorAll('button[aria-label], [role="button"][aria-label]')].filter(node =>
        visible(node) && /^(send(?: message)?|надіслати(?: повідомлення)?)$/i.test(node.getAttribute('aria-label').trim()));
    if (compose.length !== 1 || buttons.length !== 1 || compose[0].textContent.trim()) {
        return fail('Cannot identify one empty composer and its Send button. Check the conversation in ChatDesk.');
    }
    const box = compose[0], button = buttons[0];
    let container = box.parentElement;
    while (container && !container.contains(button)) container = container.parentElement;
    if (!container || container === document.body || container === document.documentElement
        || container.matches('main, [role="main"]')) return fail('Send button could not be matched to the composer.');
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
