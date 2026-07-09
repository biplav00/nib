//! Tiny, dependency-free Markdown → HTML renderer for the editor preview.
//!
//! Safe by construction: every line is HTML-escaped FIRST, then a fixed set of inline/block
//! rules re-introduce a known-good tag vocabulary. Raw HTML in the source is shown as text,
//! so a hostile .md file can't inject script or event handlers into the app webview.
//!
// ponytail: covers the common 90% (headings, bold/italic, code, links, lists, quotes, hr,
// paragraphs). No tables/nested-lists/footnotes — swap in `marked` + DOMPurify if you need them.

const esc = (s: string): string =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

// Only http(s)/mailto/relative links survive; javascript: and friends collapse to "#".
const safeHref = (url: string): string =>
  /^(https?:|mailto:|\/|#|\.)/i.test(url.trim()) ? esc(url.trim()) : "#";

function inline(text: string): string {
  let s = esc(text);
  s = s.replace(/`([^`]+)`/g, (_, c) => `<code>${c}</code>`);
  s = s.replace(/!\[([^\]]*)\]\(([^)]+)\)/g, (_, alt, url) => `<img alt="${alt}" src="${safeHref(url)}">`);
  s = s.replace(/\[([^\]]+)\]\(([^)]+)\)/g, (_, txt, url) => `<a href="${safeHref(url)}" target="_blank" rel="noreferrer">${txt}</a>`);
  s = s.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
  s = s.replace(/(^|[^*])\*([^*]+)\*/g, "$1<em>$2</em>");
  s = s.replace(/_([^_]+)_/g, "<em>$1</em>");
  return s;
}

export function renderMarkdown(src: string): string {
  const lines = src.split(/\r?\n/);
  const out: string[] = [];
  let inCode = false;
  let listOpen = false;
  const closeList = () => { if (listOpen) { out.push("</ul>"); listOpen = false; } };

  for (const line of lines) {
    const fence = /^```/.test(line);
    if (fence) {
      closeList();
      out.push(inCode ? "</code></pre>" : "<pre><code>");
      inCode = !inCode;
      continue;
    }
    if (inCode) { out.push(esc(line)); continue; }

    const h = /^(#{1,6})\s+(.*)$/.exec(line);
    if (h) { closeList(); const n = h[1].length; out.push(`<h${n}>${inline(h[2])}</h${n}>`); continue; }

    if (/^\s*([-*_])\1\1+\s*$/.test(line)) { closeList(); out.push("<hr>"); continue; }

    const li = /^\s*[-*+]\s+(.*)$/.exec(line);
    if (li) { if (!listOpen) { out.push("<ul>"); listOpen = true; } out.push(`<li>${inline(li[1])}</li>`); continue; }

    const q = /^>\s?(.*)$/.exec(line);
    if (q) { closeList(); out.push(`<blockquote>${inline(q[1])}</blockquote>`); continue; }

    if (line.trim() === "") { closeList(); continue; }

    closeList();
    out.push(`<p>${inline(line)}</p>`);
  }
  if (inCode) out.push("</code></pre>");
  closeList();
  return out.join("\n");
}
