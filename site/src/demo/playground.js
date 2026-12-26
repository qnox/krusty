const compilationTimeout = 120_000;
const coldEditDelay = 450;
const warmEditDelay = 120;

const source = document.querySelector("#demo-source");
const highlight = document.querySelector("#demo-highlight");
const code = highlight.querySelector("code");
const live = document.querySelector("#demo-live");
const run = document.querySelector("#demo-run");
const status = document.querySelector("#demo-status");
const preview = document.querySelector("#demo-output");
const diagnostics = document.querySelector("#demo-diagnostics");
let compiler;
let compiling;
let pending;
let runner;
let revision = 0;
let debounce;
let highlightKotlin;
let highlighter;
let loaded = false;

function syncScroll() {
    highlight.scrollTop = source.scrollTop;
    highlight.scrollLeft = source.scrollLeft;
}

function refreshHighlight() {
    if (!highlightKotlin) return;
    code.innerHTML = highlightKotlin(source.value);
    syncScroll();
}

function loadHighlight() {
    highlighter ??= import("./highlight.js").then((module) => {
        highlightKotlin = module.highlightKotlin;
        refreshHighlight();
        highlight.parentElement.classList.add("highlighted");
    }).catch(() => {
        highlighter = undefined;
    });
}

function showDiagnostics(message) {
    diagnostics.textContent = message;
    diagnostics.hidden = !message;
}

function closeRunner() {
    if (runner) {
        clearTimeout(runner.timeout);
        runner.frame.remove();
        runner = undefined;
    }
}

function invalidate() {
    ++revision;
    pending = undefined;
    clearTimeout(debounce);
    closeRunner();
}

function compile() {
    loadHighlight();
    invalidate();
    pending = { id: revision, source: source.value };
    status.textContent = loaded ? "Compiling…" : "Loading compiler…";
    showDiagnostics("");
    startCompilation();
}

function startCompilation() {
    if (compiling || !pending) return;
    const job = pending;
    pending = undefined;

    startWorker();
    compiling = {
        id: job.id,
        timeout: setTimeout(() => compilationFinished({
            id: job.id,
            error: `Compilation exceeded ${compilationTimeout / 1000} seconds.`,
        }), compilationTimeout),
    };
    compiler.postMessage(job);
    prepareRunner();
}

function startWorker() {
    if (compiler) return;
    const worker = new Worker(new URL("./compiler-worker.js", import.meta.url), { type: "module" });
    compiler = worker;
    worker.onmessage = ({ data }) => {
        if (data.phase === "ready") {
            loaded = true;
        } else if (data.phase === "compiling") {
            loaded = true;
            status.textContent = "Compiling…";
        } else {
            compilationFinished(data);
        }
    };
    worker.onerror = (error) => {
        if (compiler === worker) {
            compilationFinished({
                id: compiling?.id,
                error: error.message || "Could not load the compiler.",
            });
        }
    };
}

// The first interaction with the demo starts the download, module compile and library open, so
// that they overlap with the visitor reading and typing instead of delaying the first Run.
// Merely loading the page starts nothing.
function warm() {
    if (compiler) return;
    startWorker();
    compiler.postMessage({ warm: true });
}

function compilationFinished(data) {
    if (!compiling || data.id !== compiling.id) return;
    clearTimeout(compiling.timeout);
    compiling = undefined;
    if (data.error) {
        compiler.terminate();
        compiler = undefined;
        loaded = false;
    }
    if (data.id === revision) {
        if (data.error) {
            failed("Compiler error", data.error);
        } else if (data.wasm && data.loader) {
            execute(data);
        } else {
            failed("Compilation failed", data.diagnostics || "The compiler emitted no runnable program.");
        }
    } else if (!pending && !live.checked) {
        status.textContent = "Ready";
    }
    startCompilation();
}

function failed(label, message) {
    closeRunner();
    status.textContent = label;
    showDiagnostics(message);
}

function prepareRunner() {
    const frame = document.createElement("iframe");
    frame.hidden = true;
    frame.title = "Krusty program runner";
    frame.setAttribute("sandbox", "allow-scripts");
    frame.src = "/demo/runner/";
    frame.onload = () => {
        if (runner?.frame !== frame) return;
        runner.ready = true;
        sendProgram();
    };
    runner = { frame, ready: false };
    document.body.append(frame);
}

function sendProgram() {
    if (!runner?.ready || !runner.program) return;
    const program = runner.program;
    runner.program = undefined;
    runner.frame.contentWindow.postMessage(program, "*", [program.wasm.buffer]);
}

function execute({ diagnostics: warnings, loader, wasm }) {
    status.textContent = "Running…";
    showDiagnostics(warnings);
    runner.program = { loader, wasm };
    runner.timeout = setTimeout(() => failed("Timed out", "The program exceeded 30 seconds."), 30_000);
    sendProgram();
}

window.addEventListener("message", ({ source: sender, origin, data }) => {
    if (!runner || sender !== runner.frame.contentWindow || origin !== "null") return;
    if (typeof data.error === "string") {
        failed("Runtime error", data.error);
    } else if (typeof data.output === "string") {
        closeRunner();
        preview.textContent = data.output.trimEnd();
        status.textContent = "Updated";
    }
});

source.addEventListener("input", () => {
    if (live.checked) {
        invalidate();
        debounce = setTimeout(compile, loaded ? warmEditDelay : coldEditDelay);
    }
    refreshHighlight();
});
for (const target of [source, run, live]) {
    target.addEventListener("focus", warm, { once: true });
    target.addEventListener("pointerdown", warm, { once: true });
}
source.addEventListener("focus", loadHighlight);
source.addEventListener("scroll", syncScroll);
live.addEventListener("change", () => {
    clearTimeout(debounce);
    if (live.checked) {
        compile();
    } else if (!compiling && !runner) {
        status.textContent = "Ready";
    }
});
run.addEventListener("click", compile);
run.disabled = false;
live.disabled = false;
