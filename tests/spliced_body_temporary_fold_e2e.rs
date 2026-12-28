//! kotlinc runs its temporary fold over an inlined body as a node of its own before splicing it
//! (`preprocessNodeBeforeInline`), so a store and reload of a default-argument operand inside the
//! body are already folded when the caller's own pass runs. Outside an inlined body the caller's
//! pass keeps them.

use super::common;

const SOURCE: &str = "\
import java.io.OutputStream\n\
\n\
class Writers {\n\
    fun plain(w: OutputStream, html: String) {\n\
        w.write(html.toByteArray())\n\
    }\n\
\n\
    fun inRun(w: OutputStream, html: String) {\n\
        run { w.write(html.toByteArray()) }\n\
    }\n\
\n\
    fun inAlso(w: OutputStream, html: String) {\n\
        w.also { it.write(html.toByteArray()) }\n\
    }\n\
\n\
    fun inWith(w: OutputStream, html: String) {\n\
        with(w) { write(html.toByteArray()) }\n\
    }\n\
\n\
    fun inUse(w: OutputStream, html: String) {\n\
        w.use { it.write(html.toByteArray()) }\n\
    }\n\
\n\
    fun inTry(w: OutputStream, html: String) {\n\
        try {\n\
            w.write(html.toByteArray())\n\
        } catch (e: Throwable) {\n\
            throw e\n\
        }\n\
    }\n\
}\n\
";

#[test]
fn an_inlined_body_folds_its_temporaries_before_it_is_spliced() {
    let classes = common::classes_against_kotlinc_module(&[("Writers.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
