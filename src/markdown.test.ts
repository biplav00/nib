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
