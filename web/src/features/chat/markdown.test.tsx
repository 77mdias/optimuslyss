import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { commands } from "../../api/bindings";
import { MockTransport } from "../../api/mock";
import { CoreProvider } from "../../core/core";
import { TooltipProvider } from "../../components/ui/misc";
import { Markdown, splitBlocks, urlTransform } from "./Markdown";
import { resetPrefs, setPrefs } from "../../lib/prefs";

function md(text: string) {
  resetPrefs();
  setPrefs({ lang: "pt-BR" });
  const mock = new MockTransport({ scenario: "empty" });
  render(
    <CoreProvider api={commands(mock)}>
      <TooltipProvider>
        <Markdown text={text} />
      </TooltipProvider>
    </CoreProvider>,
  );
  return mock;
}

describe("Markdown (threat model req. 16)", () => {
  it("demotes headings under the message h3", () => {
    md("# Um\n\n## Dois\n\n### Três");
    expect(screen.getByRole("heading", { name: "Um" }).tagName).toBe("H4");
    expect(screen.getByRole("heading", { name: "Dois" }).tagName).toBe("H5");
    expect(screen.getByRole("heading", { name: "Três" }).tagName).toBe("H6");
  });

  it("shows raw HTML as text and never renders it", () => {
    const { container } = render(<div />);
    md("<b>negrito</b> <script>alert(1)</script> <img src=x onerror=alert(1)>");
    expect(document.querySelector("b, script, img")).toBeNull();
    expect(document.body.textContent).toContain("<b>negrito</b>");
    void container;
  });

  it("turns javascript:, data: and file: links into text", () => {
    md("[a](javascript:alert(1)) [b](data:text/html,x) [c](file:///etc/passwd) [d](https://example.com)");
    expect(screen.getAllByRole("link")).toHaveLength(1);
    const link = screen.getByRole("link");
    // No real href: the webview can never navigate to it (middle click, context menu, drag).
    expect(link.hasAttribute("href")).toBe(false);
    expect(link.getAttribute("title")).toBe("https://example.com/");
    expect(screen.getByText("a").tagName).toBe("SPAN");
    expect(urlTransform("javascript:alert(1)")).toBe("");
    expect(urlTransform("https://user:pw@example.com")).toBe("");
  });

  it("never loads images: alt text plus a link", () => {
    md("![um gráfico](https://example.com/x.png)");
    expect(document.querySelector("img")).toBeNull();
    expect(screen.getByRole("link", { name: /Imagem: um gráfico/ })).toBeTruthy();
  });

  it("code blocks have a copy button, even when the fence is still open", () => {
    md("```rust\nfn main() {\n");
    expect(screen.getByText("rust")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Copiar código" })).toBeTruthy();
    expect(document.querySelector("pre")?.textContent).toContain("fn main()");
  });

  it("wide tables scroll in a focusable region", () => {
    md("| a | b |\n|---|---|\n| 1 | 2 |");
    const region = screen.getByRole("region", { name: "Tabela, role para ver mais" });
    expect(region.getAttribute("tabindex")).toBe("0");
  });

  it("task lists are read-only", () => {
    md("- [x] feito\n- [ ] aberto");
    const boxes = screen.getAllByRole("checkbox");
    expect(boxes.every((b) => b.hasAttribute("disabled"))).toBe(true);
  });
});

describe("splitBlocks", () => {
  it("splits at blank lines but never inside a code fence", () => {
    expect(splitBlocks("a\n\nb\n\n\n```ts\nx\n\ny\n```\n\nc")).toEqual(["a", "b", "```ts\nx\n\ny\n```", "c"]);
    expect(splitBlocks("```\nopen fence\n\nstill code")).toEqual(["```\nopen fence\n\nstill code"]);
    expect(splitBlocks("~~~\n```\n\n~~~\n\nz")).toEqual(["~~~\n```\n\n~~~", "z"]);
  });
});
