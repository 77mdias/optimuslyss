import { memo, useRef, useState, type ComponentProps, type ReactElement } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { Check, Copy } from "lucide-react";
import { useT } from "../../i18n";
import { ExternalLink, safeUrl } from "../../components/external-link";
import { IconButton } from "../../components/ui/misc";

type MdNode = { type: string; value?: string; children?: MdNode[] };

/** Raw HTML in model output is shown as text, never rendered (threat model req. 16, design §5.6.7). */
function remarkHtmlAsText() {
  const walk = (n: MdNode) => {
    if (n.type === "html") n.type = "text";
    n.children?.forEach(walk);
  };
  return walk;
}

/** Only http(s) survive; anything else (javascript:, data:, file:...) becomes an empty href. */
export function urlTransform(url: string) {
  return safeUrl(url) ?? "";
}

function CodeBlock({ children }: ComponentProps<"pre">) {
  const t = useT();
  const ref = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState(false);
  const code = children as ReactElement<{ className?: string }> | undefined;
  const lang = /language-([\w+#-]+)/.exec(code?.props?.className ?? "")?.[1];
  return (
    <div className="overflow-hidden rounded-md bg-sunken">
      <div className="flex h-8 items-center justify-between border-b border-border pl-3 text-xs text-muted">
        <span>{lang}</span>
        <IconButton
          label={t(copied ? "md.code.copied" : "md.code.copy")}
          onClick={() => {
            void navigator.clipboard?.writeText(ref.current?.textContent ?? "");
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
          }}
        >
          {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
        </IconButton>
      </div>
      <pre ref={ref} tabIndex={0} className="overflow-x-auto p-3 font-mono text-sm whitespace-pre">
        {children}
      </pre>
    </div>
  );
}

const heading =
  (Tag: "h4" | "h5" | "h6") =>
  ({ children }: ComponentProps<"h1">) => <Tag>{children}</Tag>;

function useComponents(): Components {
  const t = useT();
  return {
    // The message heading is h3, so the model's headings start at h4 (design §5.6.7).
    h1: heading("h4"),
    h2: heading("h5"),
    h3: heading("h6"),
    h4: heading("h6"),
    h5: heading("h6"),
    h6: heading("h6"),
    pre: CodeBlock,
    a: ({ href, children }) => (href ? <ExternalLink href={href}>{children}</ExternalLink> : <span>{children}</span>),
    // Images are never loaded (privacy and CSP): a text with the link instead.
    img: ({ alt, src }) => {
      const label = t("md.image", { alt: alt || "" });
      return typeof src === "string" && safeUrl(src) ? <ExternalLink href={src}>{label}</ExternalLink> : <span>{label}</span>;
    },
    // GFM task list boxes: read-only, and named, since their text is not a <label>.
    input: ({ checked }) => <input type="checkbox" checked={!!checked} disabled aria-label={t(checked ? "md.task.done" : "md.task.open")} />,
    table: ({ children }) => (
      <div tabIndex={0} role="region" aria-label={t("md.table.scroll")} className="overflow-x-auto">
        <table>{children}</table>
      </div>
    ),
  };
}

/** Model content as Markdown, with no HTML, no remote images and only http(s) links. */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  const components = useComponents();
  return (
    <div className="md">
      <ReactMarkdown remarkPlugins={[remarkGfm, remarkHtmlAsText]} urlTransform={urlTransform} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
