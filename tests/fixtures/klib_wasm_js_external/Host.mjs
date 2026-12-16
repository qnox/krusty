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
