// The site serves the fonts of its `@fontsource` dependencies, so it also serves their licenses:
// the built `font-licenses.txt` has a section, with the license text, for each of them. Run after
// `npm run build`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const licenses = readFileSync(new URL("../dist/font-licenses.txt", import.meta.url), "utf8");
const manifest = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8"));
const fonts = Object.keys(manifest.dependencies).filter((name) => name.startsWith("@fontsource"));

test("the site depends on fonts", () => {
  assert.notEqual(fonts.length, 0);
});

for (const font of fonts) {
  test(`font-licenses.txt carries the license of ${font}`, () => {
    const start = licenses.indexOf(`${font}\n${"=".repeat(font.length)}\n`);
    assert.notEqual(start, -1, `no section for ${font}`);
    const next = licenses.indexOf("\n@fontsource", start + 1);
    const section = licenses.slice(start, next === -1 ? undefined : next);
    assert.match(section, /Copyright/);
    assert.match(section, /SIL Open Font License/i);
  });
}

test("every page links the font licenses", () => {
  const html = readFileSync(new URL("../dist/index.html", import.meta.url), "utf8");
  assert.match(html, /href="\/font-licenses\.txt"/);
});
