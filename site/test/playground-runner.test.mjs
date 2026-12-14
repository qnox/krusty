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

test("the playground prepares a fresh runner and discards it when its edit is replaced", async (context) => {
    context.mock.timers.enable({ apis: ["setTimeout"] });
    const elements = new Map();
    const frames = new Set();
    const jobs = [];
    const sent = [];
    let worker;
    let receive;
    const document = {
        querySelector(selector) {
            if (!elements.has(selector)) elements.set(selector, element());
            return elements.get(selector);
        },
        createElement(tag) {
            assert.equal(tag, "iframe");
            const frame = {
                contentWindow: { postMessage: (program) => sent.push(program) },
                setAttribute(name, value) { this[name] = value; },
                remove() { frames.delete(this); },
            };
            return frame;
        },
        body: { append: (frame) => frames.add(frame) },
    };
    const mocks = {
        document,
        window: { addEventListener: (_, listener) => { receive = listener; } },
        Worker: class {
            constructor() { worker = this; }
            postMessage(job) { jobs.push(job); }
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
    const editor = document.querySelector("#demo-source");
    const output = document.querySelector("#demo-output");
    const diagnostics = document.querySelector("#demo-diagnostics");
    const change = () => editor.dispatchEvent(new Event("input"));
    const finish = (result) => worker.onmessage({ data: { id: jobs.at(-1).id, ...result } });
    const frame = () => {
        assert.equal(frames.size, 1);
        const [current] = frames;
        assert.equal(current.sandbox, "allow-scripts");
        return current;
    };

    assert.equal(frames.size, 0);
    document.querySelector("#demo-run").dispatchEvent(new Event("click"));
    const first = frame();
    finish({ phase: "compiling" });
    finish({ loader: "loader", wasm: new Uint8Array([0]), diagnostics: "" });
    assert.deepEqual(sent, []);
    first.onload();
    assert.equal(sent.length, 1);
    receive({ source: first.contentWindow, origin: "null", data: { output: "Last good output" } });
    assert.equal(output.textContent, "Last good output");
    assert.equal(frames.size, 0);

    change();
    context.mock.timers.tick(120);
    const previous = frame();
    previous.onload();
    change();
    assert.equal(frames.size, 0);
    finish({ diagnostics: "stale diagnostic" });
    assert.equal(diagnostics.textContent, "");
    context.mock.timers.tick(120);
    const current = frame();
    assert.notEqual(current, previous);
    finish({ diagnostics: "unresolved reference" });
    assert.equal(frames.size, 0);
    assert.equal(diagnostics.textContent, "unresolved reference");
    assert.equal(output.textContent, "Last good output");
    assert.equal(sent.length, 1);

    change();
    context.mock.timers.tick(120);
    const ready = frame();
    ready.onload();
    finish({ loader: "loader", wasm: new Uint8Array([0]), diagnostics: "" });
    assert.equal(sent.length, 2);
    receive({ source: first.contentWindow, origin: "null", data: { output: "Stale output" } });
    assert.equal(output.textContent, "Last good output");
    receive({ source: ready.contentWindow, origin: "null", data: { output: "Ready-first output" } });
    assert.equal(output.textContent, "Ready-first output");

    change();
    context.mock.timers.tick(120);
    const slow = frame();
    finish({ loader: "loader", wasm: new Uint8Array([0]), diagnostics: "" });
    context.mock.timers.tick(30_000);
    slow.onload();
    assert.equal(frames.size, 0);
    assert.equal(sent.length, 2);
    assert.equal(diagnostics.textContent, "The program exceeded 30 seconds.");
    assert.equal(output.textContent, "Ready-first output");
});
