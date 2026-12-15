globalThis.browserBeacon = {
    value: 7,
    record(message) {
        if (message !== "beacon") throw new Error("unexpected message");
        return this.value;
    },
    byteCode() {
        return 255;
    },
};

globalThis.shortCode = 65534;

globalThis.exports = {
    value: 8,
    record(message) {
        if (message !== "second") throw new Error("unexpected message");
        return this.value;
    },
};

let recordedPulse = 0;
let registeredHandler;
globalThis.registerPulse = (handler, tag) => {
    if (tag !== 7 || typeof handler !== "function") throw new Error("invalid registration");
    registeredHandler = handler;
    return 40;
};
globalThis.recordPulse = () => {
    recordedPulse += 1;
};
globalThis.completePulse = () => {
    if (recordedPulse !== 0) throw new Error("the callback ran before completion");
    registeredHandler();
    registeredHandler();
    return recordedPulse;
};
