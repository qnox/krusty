import Prism from "prismjs";
import "prismjs/components/prism-kotlin";

export function highlightKotlin(source) {
    return Prism.highlight(source + "\n", Prism.languages.kotlin, "kotlin");
}
