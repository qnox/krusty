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

globalThis.hostNarrowCallback = (visit) => visit(255, 65535);
