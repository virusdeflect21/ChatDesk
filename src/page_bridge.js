(function () {
    if (window !== window.top || location.origin !== "https://chat.google.com") return;
    var post = function (s) { try { window.ipc.postMessage(s); } catch (e) {} };
    window.addEventListener('contextmenu', function (event) {
        var target = event.target;
        if (target instanceof Element && target.closest('[contenteditable]')?.isContentEditable) {
            // Keep Chat's handlers from suppressing the webview's editing menu.
            event.stopImmediatePropagation();
        }
    }, true);
    document.addEventListener('keydown', function (event) {
        if ((event.ctrlKey || event.metaKey) && event.key === ',') {
            event.preventDefault();
            post('settings');
        }
    }, true);
    var clean = function (v) {
        return String(v == null ? '' : v).replace(/[\t\r\n]+/g, ' ').slice(0, 200);
    };
    var notify = function (title, options) {
        post('notify\t' + clean(title) + '\t' + clean(options && options.body));
    };

    // Page-raised notifications (fallback when the native hook is unavailable).
    try {
        var Orig = window.Notification;
        if (Orig) {
            var Patched = function (title, options) {
                notify(title, options);
                return new Orig(title, options);
            };
            Patched.requestPermission = Orig.requestPermission
                ? Orig.requestPermission.bind(Orig)
                : function () { return Promise.resolve('granted'); };
            try {
                Object.defineProperty(Patched, 'permission', {
                    get: function () { return Orig.permission; }
                });
            } catch (e) {}
            Patched.maxActions = Orig.maxActions;
            window.Notification = Patched;
        }
    } catch (e) {}

    // Service-worker notifications (fallback).
    try {
        var SWR = window.ServiceWorkerRegistration;
        if (SWR && SWR.prototype && SWR.prototype.showNotification) {
            var origShow = SWR.prototype.showNotification;
            SWR.prototype.showNotification = function (title, options) {
                notify(title, options);
                return origShow.apply(this, arguments);
            };
        }
    } catch (e) {}

    // Expose app badging even in webviews without a browser-managed badge.
    try {
        var setAppBadge = navigator.setAppBadge;
        var clearAppBadge = navigator.clearAppBadge;
        navigator.setAppBadge = function (count) {
            var unread = count === undefined ? 1 : Number(count);
            if (Number.isFinite(unread) && unread >= 0) {
                post('unread:' + Math.min(99, Math.trunc(unread)));
            }
            return setAppBadge ? setAppBadge.apply(navigator, arguments) : Promise.resolve();
        };
        navigator.clearAppBadge = function () {
            post('unread:0');
            return clearAppBadge ? clearAppBadge.call(navigator) : Promise.resolve();
        };
    } catch (e) {}

    // Best effort: skip Google Chat's mostly empty "Home" landing screen
    // (the pane with its search bar) and open the conversation list
    // directly. One click per page load, retried while the UI builds.
    var skippedHome = false;
    var skipHome = function () {
        if (skippedHome) {
            return true;
        }
        var wanted = ['chats', 'conversations', 'chat', 'чати', 'чаты'];
        var nodes = document.querySelectorAll(
            'nav [aria-label], [role="navigation"] [aria-label], [role="tab"][aria-label]'
        );
        for (var i = 0; i < nodes.length; i++) {
            var node = nodes[i];
            var label = (node.getAttribute('aria-label') || '').trim().toLowerCase();
            for (var k = 0; k < wanted.length; k++) {
                if (label === wanted[k]) {
                    try {
                        node.click();
                        skippedHome = true;
                        return true;
                    } catch (e) {}
                }
            }
        }
        return false;
    };
    var skipTries = 0;
    var skipTimer = setInterval(function () {
        skipTries += 1;
        if (skipHome() || skipTries >= 20) {
            clearInterval(skipTimer);
        }
    }, 400);

})();
