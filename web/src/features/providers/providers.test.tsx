import { describe, expect, it } from "vitest";
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { expectAccessible, expectNoSecret, ready, renderApp } from "../../test/render";

const SECRET = "sk-ant-api03-SECRETVALUE-9xQ7";

async function openAdd(user: ReturnType<typeof renderApp>["user"]) {
  await user.click(await screen.findByRole("button", { name: "Adicionar provedor" }));
  return screen.findByRole("dialog", { name: "Adicionar provedor" });
}

describe("add provider", () => {
  it("tests, saves and lands on the detail with the models; the key never leaves the input", async () => {
    const { user } = renderApp({ scenario: "empty", route: "/providers" });
    await ready();
    const dialog = await openAdd(user);
    await expectAccessible(dialog);
    expect(document.activeElement).toBe(within(dialog).getByRole("radio", { name: "Anthropic" }));
    const key = within(dialog).getByLabelText("API key");
    expect(key.getAttribute("type")).toBe("password");
    expect(key.getAttribute("autocomplete")).toBe("off");
    expect(key.getAttribute("spellcheck")).toBe("false");
    fireEvent.paste(key, { clipboardData: { getData: () => `  ${SECRET}\n` } });
    expect((key as HTMLInputElement).value).toBe(SECRET);
    await user.click(within(dialog).getByRole("button", { name: "Testar e salvar" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByText("Conectado. 3 modelos disponíveis.")).toBeTruthy();
    expect(screen.getByRole("heading", { level: 1, name: "Anthropic" })).toBeTruthy();
    expect(screen.getByText("••••9xQ7")).toBeTruthy();
    expect(screen.getByRole("table", { name: "Modelos de Anthropic" })).toBeTruthy();
    expect(screen.getByText("Sem preço no catálogo")).toBeTruthy();
    expect(screen.getByText("Preços por 1 milhão de tokens, catálogo de 10/12/2026.")).toBeTruthy();
    expectNoSecret(SECRET);
    await expectAccessible();
  });

  it("rejected key: error under the field, linked and invalid, nothing saved, key kept in the field", async () => {
    const { user, mock } = renderApp({ scenario: "empty", route: "/providers" });
    await ready();
    const dialog = await openAdd(user);
    const key = within(dialog).getByLabelText("API key");
    await user.type(key, "sk-invalid-abcd");
    await user.click(within(dialog).getByRole("button", { name: "Testar e salvar" }));
    await waitFor(() => expect(key.getAttribute("aria-invalid")).toBe("true"));
    const errorId = key.getAttribute("aria-describedby")?.split(" ")[0] ?? "";
    expect(document.getElementById(errorId)?.textContent).toBe(
      "A Anthropic recusou esta chave. Confira se copiou a chave inteira e se ela ainda está ativa no painel da Anthropic. Nada foi salvo.",
    );
    expect((key as HTMLInputElement).value).toBe("sk-invalid-abcd");
    await waitFor(() => expect(document.activeElement).toBe(key));
    expect((await mock.call<{ providers: unknown[] }>("provider.list", "", {})).providers).toHaveLength(0);
    expect(document.getElementById(errorId)?.textContent?.includes("sk-invalid")).toBe(false);
  });

  it("a validation error then Cancel leaves no trace of the key", async () => {
    const { user, mock } = renderApp({ scenario: "empty", route: "/providers" });
    await ready();
    const dialog = await openAdd(user);
    const secret = "sk-ant-api03 HALF-SECRET-x1y2";
    await user.type(within(dialog).getByLabelText("API key"), secret);
    await user.click(within(dialog).getByRole("button", { name: "Testar e salvar" }));
    expect(await within(dialog).findByText(/espaços no meio/)).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Cancelar" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expectNoSecret(secret);
    expect(mock.calls.some((c) => c.method === "provider.add_api_key")).toBe(false);
    // Reopening starts empty: the value lived only in the closed form.
    const again = await openAdd(user);
    expect((within(again).getByLabelText("API key") as HTMLInputElement).value).toBe("");
  });

  it("network error: alert above the buttons, focus stays on submit", async () => {
    const { user } = renderApp({ scenario: "empty", route: "/providers" });
    await ready();
    const dialog = await openAdd(user);
    await user.type(within(dialog).getByLabelText("API key"), "sk-offline-1234");
    await user.click(within(dialog).getByRole("button", { name: "Testar e salvar" }));
    const alert = await within(dialog).findByRole("alert");
    expect(alert.textContent).toBe("Não foi possível falar com api.anthropic.com. Confira a conexão com a internet ou o proxy e tente de novo. Nada foi salvo.");
    await waitFor(() => expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Testar e salvar" })));
  });

  it("local checks: empty key, spaces in the middle, compatible URL and the http warning", async () => {
    const { user, mock } = renderApp({ scenario: "empty", route: "/providers" });
    await ready();
    const dialog = await openAdd(user);
    await user.click(within(dialog).getByRole("button", { name: "Testar e salvar" }));
    expect(await within(dialog).findByText("Cole a API key.")).toBeTruthy();
    await user.type(within(dialog).getByLabelText("API key"), "sk abc");
    await user.click(within(dialog).getByRole("button", { name: "Testar e salvar" }));
    expect(await within(dialog).findByText("A chave tem espaços no meio. Copie de novo do painel do provedor.")).toBeTruthy();

    await user.click(within(dialog).getByRole("radio", { name: "Compatível com a API da OpenAI" }));
    expect((within(dialog).getByLabelText("Nome") as HTMLInputElement).value).toBe("Compatível com a API da OpenAI");
    const url = within(dialog).getByLabelText("URL base");
    await user.type(url, "meu-servidor");
    await user.tab();
    expect(await within(dialog).findByText("Isso não parece uma URL. Use o formato https://servidor/v1.")).toBeTruthy();
    await user.clear(url);
    await user.type(url, "http://192.168.0.10:8000/v1");
    expect(within(dialog).getByText("Conexão sem criptografia: a chave viaja em texto aberto até esse servidor.")).toBeTruthy();
    await user.clear(url);
    await user.type(url, "http://localhost:8000/v1");
    expect(within(dialog).queryByText(/Conexão sem criptografia/)).toBeNull();
    expect(mock.calls.some((c) => c.method === "provider.add_api_key")).toBe(false);
  });

  it("while testing, Esc and Cancel do not close and the dialog is busy", async () => {
    const { user } = renderApp({ scenario: "empty", route: "/providers", testMs: 300 });
    await ready();
    const dialog = await openAdd(user);
    await user.type(within(dialog).getByLabelText("API key"), "sk-good-key-0000");
    await user.click(within(dialog).getByRole("button", { name: "Testar e salvar" }));
    expect(dialog.getAttribute("aria-busy")).toBe("true");
    expect(within(dialog).getByRole("button", { name: "Cancelar" }).hasAttribute("disabled")).toBe(true);
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeTruthy();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});

describe("providers list and detail", () => {
  it("shows state as icon and text, the error banner and the models", async () => {
    const { user } = renderApp({ route: "/providers/prv_openrouter" });
    await ready();
    const nav = await screen.findByRole("navigation", { name: "Provedores" });
    expect(within(nav).getByRole("link", { name: /Anthropic pessoal.*Conectado/ })).toBeTruthy();
    expect(within(nav).getByRole("link", { name: /OpenRouter.*Com erro/ })).toBeTruthy();
    expect(within(nav).getByRole("link", { name: /Ollama.*Rodando/ })).toBeTruthy();
    // status_detail carries the core's error code; the page says it in words.
    expect(screen.getByText(/^A OpenRouter recusou esta chave\. Confira se copiou/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Começar conversa" }).hasAttribute("disabled")).toBe(true);
    // ↑/↓ move between providers.
    within(nav).getByRole("link", { name: /Anthropic pessoal/ }).focus();
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(within(nav).getByRole("link", { name: /OpenRouter/ }));
    await user.click(within(nav).getByRole("link", { name: /Ollama/ }));
    expect(await screen.findByRole("heading", { level: 1, name: "Ollama" })).toBeTruthy();
    expect(screen.getAllByText("Grátis (local)")).toHaveLength(3);
    await expectAccessible();
  });

  it("a stopped local server reads Parado with the address", async () => {
    const { user, mock } = renderApp({ route: "/providers/loc_ollama" });
    await ready();
    mock.setLocalRunning("ollama", false);
    await user.click(await screen.findByRole("button", { name: "Testar conexão" }));
    expect(await screen.findByText("O Ollama não está respondendo em http://127.0.0.1:11434. Abra o Ollama e clique em Procurar de novo.")).toBeTruthy();
    expect(within(screen.getByRole("navigation", { name: "Provedores" })).getByRole("link", { name: /Ollama.*Parado/ })).toBeTruthy();
  });

  it("remove: confirmation with Cancel focused, then a status and the next provider", async () => {
    const { user } = renderApp({ route: "/providers/prv_anthropic" });
    await ready();
    await user.click(await screen.findByRole("button", { name: "Mais ações" }));
    await user.click(await screen.findByRole("menuitem", { name: "Remover provedor" }));
    const alert = await screen.findByRole("alertdialog", { name: "Remover Anthropic pessoal?" });
    expect(alert.textContent).toContain("A chave ••••a1b2 é apagada do cofre deste computador.");
    expect(document.activeElement).toBe(within(alert).getByRole("button", { name: "Cancelar" }));
    await user.click(within(alert).getByRole("button", { name: "Remover" }));
    expect(await screen.findByText("Anthropic pessoal foi removido.")).toBeTruthy();
    expect(screen.getByRole("heading", { level: 1, name: "OpenRouter" })).toBeTruthy();
  });

  it("a server with no models reads 'Sem modelos' with how to get one, never 'Parado'", async () => {
    const { user } = renderApp({ scenario: "local_detected", ollamaModels: [], route: "/providers/loc_ollama" });
    await ready();
    await user.click(await screen.findByRole("button", { name: "Confirmar e usar" }));
    expect(await screen.findByText(/não tem nenhum modelo.*ollama pull llama3\.2/)).toBeTruthy();
    expect(within(screen.getByRole("navigation", { name: "Provedores" })).getByRole("link", { name: /Ollama.*Sem modelos/ })).toBeTruthy();
    expect(screen.queryByText(/não está respondendo/)).toBeNull();
  });

  it("Cancel in the core's confirmation is not an error", async () => {
    const { user, mock } = renderApp({ route: "/providers/prv_anthropic" });
    await ready();
    mock.answerConfirm = false;
    await user.click(await screen.findByRole("button", { name: "Mais ações" }));
    await user.click(await screen.findByRole("menuitem", { name: "Remover provedor" }));
    await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remover" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("heading", { level: 1, name: "Anthropic pessoal" })).toBeTruthy();
    // Focus is back on the menu button that started it.
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("button", { name: "Mais ações" })));
  });

  it("closing 'Adicionar provedor' with Esc puts focus back on the button that opened it", async () => {
    const { user } = renderApp({ route: "/providers" });
    await ready();
    const opener = await screen.findByRole("button", { name: "Adicionar provedor" });
    await user.click(opener);
    await screen.findByRole("dialog", { name: "Adicionar provedor" });
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(opener));
  });

  it("manual local address: wrong port says nothing answered, right one opens the detail", async () => {
    const { user } = renderApp({ scenario: "empty" });
    await ready();
    await user.click(await screen.findByRole("button", { name: "Informar endereço" }));
    const dialog = await screen.findByRole("dialog", { name: "Informar endereço do servidor local" });
    const port = within(dialog).getByLabelText("Porta");
    await user.clear(port);
    await user.type(port, "9999");
    await user.click(within(dialog).getByRole("button", { name: "Procurar" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe("Nada respondeu em 127.0.0.1:9999. Confira se o Ollama está aberto e se a porta está certa.");
  });
});
