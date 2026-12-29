//! One file of every kind, and texts that are easy to show wrong.

use brxsys_review_provider_api::{File, NoDiff};

use crate::diff::{added, changed, deleted, generated, hunk, renamed, without_diff};

pub fn files() -> Vec<File> {
    let long = |words: &str| words.repeat(60);
    vec![
        added(
            "docs/Überblick – árvíztűrő  notes.md",
            "# Áttekintés\n\nÁrvíztűrő tükörfúrógép, Straße, 漢字とかな, 👩‍👩‍👧 and \u{202e}backwards\u{202c}.\n",
        ),
        added("docs/empty file.txt", ""),
        deleted(
            "src/old/banner.ts",
            "export const banner = 'Sale!'\nexport const until = '1 May'\n",
        ),
        renamed(
            "assets/logo old.svg",
            changed("assets/logo.svg", String::new()),
        ),
        renamed(
            "src/format/money.ts",
            changed("src/shared/money.ts", hunk(1, 1, "", MONEY)),
        ),
        changed(
            "src/html & quotes/<b>bold</b> \"file\".html",
            hunk(1, 1, "<body>", HTML),
        ),
        changed("src/tabs.go", hunk(7, 7, "func main() {", TABS)),
        changed(
            "src/looks like a diff.sql",
            hunk(1, 1, "", LOOKS_LIKE_A_DIFF),
        ),
        changed("src/no newline.txt", hunk(1, 1, "", NO_NEWLINE)),
        changed("src/newline added.txt", hunk(1, 1, "", NEWLINE_ADDED)),
        changed("src/windows.bat", hunk(1, 1, "", WINDOWS)),
        added(
            "src/long lines.txt",
            &format!(
                "Short.\n{}\n{}\n",
                long("a very long line "),
                long("長い行 ")
            ),
        ),
        generated(added(
            "dist/app.min.js",
            &"!function(){console.log(1)}();".repeat(2000),
        )),
        generated(changed("pnpm-lock.yaml", hunk(3, 3, "", LOCK))),
        changed(
            "packages/web/src/components/forms/inputs/DateInput.tsx",
            hunk(12, 12, "export function DateInput() {", INPUT),
        ),
        without_diff(NoDiff::Binary, added("public/truck.png", "")),
        without_diff(
            NoDiff::TooLarge,
            changed("fixtures/catalog.jsonl", String::new()),
        ),
    ]
}

const MONEY: &str = " /** Writes an amount in cents. */
 export function formatMoney(cents: number): string {
-  return `${(cents / 100).toFixed(2)} EUR`
+  return `€${(cents / 100).toFixed(2)}`
 }
";

const HTML: &str = " <main>
-  <img src=x onerror=\"alert('an image')\">
+  <script>alert(\"&amp; &lt;\")</script>
+  </span></div></code><h1>Not a title</h1>
 </main>
";

const TABS: &str = " \tfor _, card := range cards {
-\t\tfmt.Println(card.ID)
+\t\tfmt.Println(card.ID,\tcard.Title)
+
 \t}
";

const LOOKS_LIKE_A_DIFF: &str = " @@ -1,2 +1,2 @@ this is a line of the file
--- a comment that was removed
+++ i;
 diff --git a/x b/x
";

const NO_NEWLINE: &str = " First
-The end
\\ No newline at end of file
+The very end
\\ No newline at end of file
";

const NEWLINE_ADDED: &str = " First
-The end
\\ No newline at end of file
+The end
";

const WINDOWS: &str = " @echo off\r
-echo old\r
+echo new\r
";

const LOCK: &str = " packages:
 
-  dates@1.0.0:
+  dates@1.1.0:
";

const INPUT: &str = "   const [value, setValue] = useState('')
-  return <input value={value} />
+  return <input type=\"date\" value={value} onChange={(event) => setValue(event.target.value)} />
 }
";
