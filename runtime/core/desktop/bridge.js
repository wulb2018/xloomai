(() => {
    "use strict";
    if (self !== top || location.href !== __ENTRY__) return;
    // Only a host-authorized pick can issue a file reference.
    for (const name of ["showOpenFilePicker", "showSaveFilePicker", "showDirectoryPicker"]) {
        Object.defineProperty(window, name, {value: undefined});
    }
    addEventListener("click", e => {
        if (e.composedPath().some(c => c instanceof HTMLInputElement && c.type === "file"))
            e.preventDefault();
    }, true);
    const show = HTMLInputElement.prototype.showPicker;
    if (show) Object.defineProperty(HTMLInputElement.prototype, "showPicker", {
        value() {
            if (this.type === "file") throw new DOMException("Denied", "SecurityError");
            return show.call(this);
        }
    });
    const identity = Object.freeze({id: __ID__, generation: __GEN__});
    const post = __POST__;
    let gesture = false;
    for (const name of ['click', 'keydown']) addEventListener(name, e => {
        gesture = e.isTrusted;
        setTimeout(() => { gesture = false; }, 0);
    }, true);
    let callback;
    const receive = fn => {
        if (typeof fn !== "function") throw new TypeError("callback");
        callback = fn;
    };
    const send = packet => {
        const raw = JSON.stringify(packet);
        if (!raw || new TextEncoder().encode(raw).length > 524288) throw new RangeError("message");
        post(raw, gesture && navigator.userActivation.isActive);
    };
    const dispatch = reply => {
        if (reply?.document?.id === identity.id && reply.document.generation === identity.generation)
            callback?.(reply);
    };
    Object.defineProperty(window, "xloom", {
        value: Object.freeze({document: identity, send, receive})
    });
    __LISTEN__
    addEventListener("pagehide", () => {callback = undefined;}, {once: true});
})();
