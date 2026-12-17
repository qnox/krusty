import assert from "node:assert/strict";
import { test } from "node:test";

function element() {
    return Object.assign(new EventTarget(), {
        checked: true,
        value: "",
        textContent: "",
        querySelector() { return this; },
        parentElement: { classList: { add() {} } },
    });
}

test("the compiler starts on the first interaction and not on page load", async (context) => {
    context.mock.timers.enable({ apis: ["setTimeout"] });
    const elements = new Map();
    const workers = [];
    const mocks = {
        document: {
            querySelector(selector) {
                if (!elements.has(selector)) elements.set(selector, element());
                return elements.get(selector);
            },
            createElement: () => ({ setAttribute() {}, remove() {} }),
            body: { append() {} },
        },
        window: { addEventListener() {} },
        Worker: class {
            messages = [];
            constructor() { workers.push(this); }
            postMessage(message) { this.messages.push(message); }
        },
    };
    for (const [name, mock] of Object.entries(mocks)) {
        const previous = Object.getOwnPropertyDescriptor(globalThis, name);
        Object.defineProperty(globalThis, name, { configurable: true, value: mock });
        context.after(() => {
            if (previous) Object.defineProperty(globalThis, name, previous);
            else delete globalThis[name];
        });
    }

    await import("../src/demo/playground.js");
    const editor = mocks.document.querySelector("#demo-source");
    const run = mocks.document.querySelector("#demo-run");
    const status = mocks.document.querySelector("#demo-status");

    assert.equal(workers.length, 0, "loading the page starts nothing");

    editor.dispatchEvent(new Event("focus"));
    assert.equal(workers.length, 1);
    assert.deepEqual(workers[0].messages, [{ warm: true }]);
    assert.equal(status.textContent, "");

    editor.dispatchEvent(new Event("pointerdown"));
    run.dispatchEvent(new Event("pointerdown"));
    assert.equal(workers.length, 1, "later interactions reuse the warming worker");
    assert.equal(workers[0].messages.length, 1);

    run.dispatchEvent(new Event("click"));
    assert.equal(workers.length, 1, "Run reuses the warmed worker");
    assert.equal(workers[0].messages.length, 2);
    assert.equal(workers[0].messages[1].source, "");

    workers[0].onmessage({ data: { phase: "ready" } });
    assert.equal(status.textContent, "Loading compiler…", "readiness alone does not change the status of a pending Run");
});
