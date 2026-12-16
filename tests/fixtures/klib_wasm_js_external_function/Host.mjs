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
