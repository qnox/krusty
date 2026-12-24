const recorded = [];

globalThis.hostSum = (left, right) => left + right;
globalThis.hostGreet = (name) => "hello " + name;
globalThis.hostRenamedFlip = (flag) => !flag;
globalThis.hostRecord = (message) => {
    recorded.push(message);
    if (recorded.length === 2 && recorded.join() !== "first,second") throw new Error("unexpected messages");
};
globalThis.hostNarrow = () => 255;
globalThis.hostCounter = (start) => ({ total: () => start + 2 });

globalThis.hostRun = (task) => {
    if (typeof task !== "function") throw new Error("expected a function");
    task();
};
globalThis.hostMap = (value, transform) => transform(value) + 1;
globalThis.hostDescribe = (flag, name, render) => render(flag, name.toUpperCase());
globalThis.hostMaybe = (task) => {
    if (task !== null) throw new Error("expected null");
};

globalThis.hostChar = (code) => code + 1;
globalThis.hostLong = (value) => {
    if (typeof value !== "bigint") throw new Error("expected a BigInt");
    return value + 1n;
};
globalThis.hostUnsigned = (byte, short, int, long) => {
    if (byte !== 250 || short !== 65000 || int !== 4000000000 || long !== 18446744073709551615n) {
        throw new Error("unexpected unsigned values");
    }
    return int + 1;
};
globalThis.hostWide = (visit) => visit(66, 1n, 4000000000, 18446744073709551615n);

globalThis.hostPrivateAdd = (left, right) => left + right;
globalThis.hostPrivateTick = (handler, delay) => {
    if (delay !== 1) throw new Error("unexpected delay");
    handler();
};

globalThis.hostReferences = (visit) => {
    const first = { total: () => 1 };
    const second = { total: () => 2 };
    if (visit(first, null) !== null || visit(first, second) !== first || visit(second, first) !== second) {
        throw new Error("unexpected references");
    }
    return visit(first, second).total();
};

globalThis.hostCompose = (transform) => {
    const composed = transform((value) => value + 1);
    if (typeof composed !== "function") throw new Error("expected a function");
    return composed(5);
};

globalThis.hostFunctionResult = () => () => 7;

globalThis.hostFactory = (visit) => visit(() => () => 20);

globalThis.hostNarrowCallback = (visit) => visit(255, 65535);

globalThis.hostMaybeInt = (value) => (value === null ? null : value + 1);
globalThis.hostMaybeBoolean = (value) => (value === null ? null : !value);
globalThis.hostMaybeLong = (value) => (value === null ? null : value + 1n);
globalThis.hostMaybeChar = (value) => (value === null ? null : value + 1);
globalThis.hostMaybeUnsigned = (value) => (value === null ? null : value + 1);
globalThis.hostNullableCallback = (visit) => {
    if (visit(null, true) !== 7n || visit(null, false) !== null || visit(21, null) !== 42n) {
        throw new Error("unexpected nullable callback results");
    }
    return 1;
};
