import { expect, test, type Page } from "@playwright/test";

/**
 * The M1 demo against the real core (oly-server, OLY_FAKE_PROVIDER=1): add a key, chat with
 * streaming, switch model mid-chat, see the cost panel. The fake endpoint lists one model,
 * `fake-model`, per provider and echoes the user message in small deltas.
 */

const PASSWORD = "e2e senha comprida 2026";

/** Past boot and the vault, whatever this machine's keyring answers. */
async function openApp(page: Page) {
  await page.goto("/");
  const rail = page.getByRole("navigation", { name: "Principal" });
  const create = page.getByRole("heading", { name: "Proteja suas chaves com uma senha" });
  const unlock = page.getByRole("heading", { name: "Digite a senha do Optimuslyss" });
  await expect(rail.or(create).or(unlock)).toBeVisible({ timeout: 20_000 });
  if (await create.isVisible()) {
    await page.getByLabel("Senha", { exact: true }).fill(PASSWORD);
    await page.getByLabel("Confirme a senha").fill(PASSWORD);
    await page.getByRole("button", { name: "Criar senha" }).click();
  } else if (await unlock.isVisible()) {
    await page.getByLabel("Senha", { exact: true }).fill(PASSWORD);
    await page.getByRole("button", { name: "Destrancar" }).click();
  }
  await expect(rail).toBeVisible();
}

async function addKey(page: Page, vendor: string, key: string) {
  await page.getByRole("link", { name: /Prove.?dores/ }).click();
  await page.getByRole("button", { name: "Adicionar provedor" }).click();
  const dialog = page.getByRole("dialog", { name: "Adicionar provedor" });
  await dialog.getByRole("radio", { name: vendor, exact: true }).check();
  await dialog.getByLabel("API key").fill(key);
  await dialog.getByRole("button", { name: "Testar e salvar" }).click();
  await expect(dialog).toBeHidden({ timeout: 20_000 });
  await expect(page.getByText(/Conectado\. 1 modelo disponível\./)).toBeVisible();
  await expect(page.getByText(`••••${key.slice(-4)}`)).toBeVisible();
  // The key is never on the page after saving (design §16).
  expect(await page.content()).not.toContain(key);
}

async function send(page: Page, text: string) {
  const box = page.getByRole("textbox", { name: "Mensagem" });
  await box.fill(text);
  await box.press("Enter");
}

test("add a key, chat with streaming, switch model, see the cost", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page);

  await addKey(page, "Anthropic", "sk-e2e-anthropic-0001");
  await addKey(page, "OpenAI", "sk-e2e-openai-0002");

  // Start from the OpenAI provider's page: a new chat with its model.
  await page.getByRole("button", { name: "Começar conversa" }).click();
  await send(page, "Olá, núcleo real");
  await expect(page).toHaveURL(/#\/chat\/.+/);
  // M2: the heading names the agent ("Assistente · fake-model, 09:37").
  const replies = page.getByRole("article").filter({ has: page.getByRole("heading", { name: /fake-model, / }) });
  await expect(replies.last()).toContainText("Olá, núcleo real", { timeout: 20_000 });
  await expect(page.getByTestId("chat-status")).toHaveText("Resposta pronta.", { timeout: 20_000 });
  await expect(replies.last()).toContainText(/entrada · .* saída/);

  // Switch to the Anthropic provider's model mid-chat.
  await page.keyboard.press("Control+Shift+M");
  await page.getByPlaceholder("Buscar modelo…").fill("Anthropic");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("chat-status")).toHaveText("Vale a partir da próxima mensagem.");
  await send(page, "Segunda pergunta");
  await expect(page.getByRole("separator")).toContainText("Modelo trocado para fake-model");
  await expect(replies).toHaveCount(2, { timeout: 20_000 });
  await expect(replies.last()).toContainText("Segunda pergunta", { timeout: 20_000 });

  // The cost panel has both turns; fake-model has no catalog price, so its cost is unknown, never zero.
  await page.getByRole("link", { name: "Custos" }).click();
  const byModel = page.locator("section").filter({ has: page.getByRole("heading", { name: "Por modelo" }) });
  await expect(byModel.getByRole("row", { name: /fake-model/ })).toHaveCount(2);
  await expect(page.getByText(/\+ custo desconhecido de 2 modelos/)).toBeVisible();
  await expect(page.getByText(/^Estimativa pela tabela de preços do catálogo de/)).toBeVisible();
});
