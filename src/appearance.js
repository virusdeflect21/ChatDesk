function appearance(palette, compact, sunset) {
    if (location.origin !== 'https://chat.google.com' || !document.head || !document.body) return;
    document.getElementById('chatdesk-theme')?.remove();
    document.getElementById('chatdesk-art')?.remove();
    const style = document.createElement('style');
    style.id = 'chatdesk-theme';
    if (palette) {
        const background = sunset ? 'linear-gradient(155deg, #2c2252, #743751 62%, #ac615d)' : palette.background;
        style.textContent = `
            :root, body {
                --gm3-sys-color-surface: ${palette.background};
                --gm3-sys-color-surface-container: ${palette.surface};
                --gm3-sys-color-on-surface: ${palette.text};
                --gm3-sys-color-primary: ${palette.accent};
            }
            body, [role="main"], main { background: ${background} !important; color: ${palette.text} !important; }
            [role="navigation"], [role="complementary"] { background-color: ${palette.surface} !important; color: ${palette.text} !important; }
            :is(main, [role="main"], [role="navigation"]) :is([role="heading"], [data-message-id], [data-msg-id]) { color: ${palette.text} !important; }
            :is(main, [role="main"], [role="navigation"]) a { color: ${palette.accent} !important; }
            #chatdesk-art { position: fixed; bottom: 10%; right: 5%; z-index: 1; pointer-events: none;
                opacity: .17; color: ${palette.accent}; font: 14px monospace; white-space: pre; }
        `;
        if (palette.art) {
            const art = document.createElement('pre');
            art.id = 'chatdesk-art';
            art.setAttribute('aria-hidden', 'true');
            art.textContent = palette.art;
            document.body.appendChild(art);
        }
    }
    if (compact) style.textContent += `
        :is(nav, [role="navigation"]) :is(a, [role="tab"], [role="treeitem"]):is(
            [aria-label="Home" i], [aria-label="Головна" i], [aria-label="Discover" i],
            [aria-label="Explore apps" i], [aria-label="Help" i]) { display: none !important; }
    `;
    document.head.appendChild(style);
}
