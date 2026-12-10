import DOMPurify from "dompurify";
import { Marked } from "marked";

const marked = new Marked({
  gfm: true,
  breaks: true,
});

DOMPurify.addHook("afterSanitizeAttributes", (node) => {
  if (node instanceof Element && node.tagName === "A") {
    const href = node.getAttribute("href") ?? "";
    if (/^https?:/i.test(href)) {
      node.setAttribute("target", "_blank");
      node.setAttribute("rel", "noopener noreferrer");
    }
  }
});

const htmlCache = new Map<string, string>();

export function renderMarkdown(markdown: string): DocumentFragment {
  let cleanHtml = htmlCache.get(markdown);
  if (cleanHtml === undefined) {
    const rawHtml = marked.parse(markdown, { async: false }) as string;
    cleanHtml = DOMPurify.sanitize(rawHtml);
    if (htmlCache.size >= 200) {
      const oldest = htmlCache.keys().next().value;
      if (oldest !== undefined) htmlCache.delete(oldest);
    }
    htmlCache.set(markdown, cleanHtml);
  }
  const template = document.createElement("template");
  template.innerHTML = cleanHtml;
  return template.content;
}
