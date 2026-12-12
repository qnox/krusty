globalThis.browserBeacon = {
    value: 7,
    record(message) {
        if (message !== "beacon") throw new Error("unexpected message");
        return this.value;
    },
};
