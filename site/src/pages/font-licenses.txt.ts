// The licenses of the fonts this site serves. The fonts are the `@fontsource-variable` packages
// `package.json` depends on, each under the SIL Open Font License, which asks that its text travel
// with the font files. The page reads every such package's own LICENSE, so a font added to the
// dependencies is covered without a change here.
// Paths are from the site directory, where the build runs.
import { readFileSync } from "node:fs";
import type { APIRoute } from "astro";

const manifest = JSON.parse(readFileSync("package.json", "utf8"));

export const GET: APIRoute = () => {
  const fonts = Object.keys(manifest.dependencies).filter((name) => name.startsWith("@fontsource"));
  const sections = fonts.map((name) => {
    const license = readFileSync(`node_modules/${name}/LICENSE`, "utf8").trim();
    return `${name}\n${"=".repeat(name.length)}\n\n${license}\n`;
  });
  return new Response(sections.join("\n\n"), { headers: { "Content-Type": "text/plain; charset=utf-8" } });
};
