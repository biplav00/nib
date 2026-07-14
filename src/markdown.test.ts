import { expect, test } from "vitest";
import { renderMarkdown } from "./markdown";

test("renders common markdown", () => {
  const html = renderMarkdown("# Title\n\nsome **bold** and `code`\n\n- a\n- b");
  expect(html).toContain("<h1>Title</h1>");
  expect(html).toContain("<strong>bold</strong>");
  expect(html).toContain("<code>code</code>");
  expect(html).toContain("<li>a</li>");
});

test("escapes raw HTML — no injection from file content", () => {
  const html = renderMarkdown('<img src=x onerror="alert(1)">\n\n[x](javascript:alert(1))');
  expect(html).not.toContain("<img src=x"); // no live element — escaped to text
  expect(html).toContain("&lt;img");
  expect(html).toContain('href="#"'); // javascript: link neutralised
});

test("fenced code is escaped, not interpreted", () => {
  const html = renderMarkdown("```\n<b>x</b>\n```");
  expect(html).toContain("<pre><code>");
  expect(html).toContain("&lt;b&gt;x&lt;/b&gt;");
});

test("a hard-wrapped paragraph is ONE <p>, not one per line", () => {
  // Straight from the README: these three source lines are a single paragraph. The renderer
  // used to emit a <p> per line, chopping every wrapped paragraph into fragments.
  const html = renderMarkdown(
    "A from-scratch, **blazingly fast** GUI terminal, built as a personal\n" +
      "daily-driver. Tauri (Rust) shell + a SolidJS webview UI, with the\n" +
      "terminal grid rendered by xterm.js.",
  );
  expect(html.match(/<p>/g)?.length).toBe(1);
  expect(html).toContain("personal daily-driver."); // soft line break becomes a space
  expect(html).toContain("<strong>blazingly fast</strong>");
});

test("a blank line still separates paragraphs", () => {
  const html = renderMarkdown("first para\nstill first\n\nsecond para");
  expect(html.match(/<p>/g)?.length).toBe(2);
  expect(html).toContain("<p>first para still first</p>");
});

test("inline code is literal — emphasis rules do not run inside it", () => {
  // Also from the README: `nib_<version>_universal.dmg` rendered as "nib<version>universal.dmg"
  // because the italic rule ate the underscores inside the code span.
  const html = renderMarkdown("Grab `nib_<version>_universal.dmg` from the release.");
  expect(html).toContain("<code>nib_&lt;version&gt;_universal.dmg</code>");
  expect(html).not.toContain("<em>");
  // Emphasis outside a code span still works alongside it.
  const mixed = renderMarkdown("run `a_b_c` and _really_ mean it");
  expect(mixed).toContain("<code>a_b_c</code>");
  expect(mixed).toContain("<em>really</em>");
});
