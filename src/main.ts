import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

// ---- Types mirrored from the Rust backend (camelCase serde) ----

type State =
  | "anthropicDefault"
  | "custom"
  | "otherEndpoint"
  | "otherThirdParty"
  | "notSet"
  | "notInstalled"
  | "managedByPolicy"
  | "error";

type Group = "claudeCode" | "vsCode" | "desktop";
type Overall = "anthropic" | "custom" | "mixed";
type AuthScheme = "bearer" | "x-api-key";

interface TargetRow {
  id: string;
  label: string;
  group: Group;
  state: State;
  endpoint: string | null;
  detail: string | null;
  warnings: string[];
  enabled: boolean;
}

interface ClaudeCodeModels {
  opus?: string;
  sonnet?: string;
  haiku?: string;
  defaultModel?: string;
}

interface DesktopModel {
  name: string;
  behavesAs?: string;
}

interface ProfileView {
  baseUrl: string;
  hasKey: boolean;
  authScheme: AuthScheme;
  claudeCodeModels: ClaudeCodeModels;
  desktopModels: DesktopModel[];
  warnings: string[];
}

interface StatusReport {
  profile: ProfileView | null;
  canSwitch: boolean;
  targets: TargetRow[];
  overall: Overall;
  tooltip: string;
  backupsDir: string;
}

type OutcomeKind = "changed" | "alreadyInState" | "skipped" | "failed";

interface Outcome {
  id: string;
  label: string;
  kind: OutcomeKind;
  message: string | null;
  followUp: string | null;
  desktopRestart: boolean;
}

interface OperationReport {
  operation: "apply" | "restore";
  outcomes: Outcome[];
  followUps: string[];
  offerDesktopRestart: boolean;
}

type TestResult =
  | { kind: "success"; models: number }
  | { kind: "authRejected"; status: number }
  | { kind: "unreachable"; reason: string }
  | { kind: "httpError"; status: number };

// ---- Helpers ----

const $ = <T extends HTMLElement>(id: string): T => {
  const el = document.getElementById(id);
  if (!el) throw new Error(`missing #${id}`);
  return el as T;
};

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  opts: { cls?: string; text?: string } = {},
  ...children: (Node | null)[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (opts.cls) node.className = opts.cls;
  if (opts.text !== undefined) node.textContent = opts.text;
  for (const c of children) if (c) node.appendChild(c);
  return node;
}

const STATE_LABEL: Record<State, string> = {
  anthropicDefault: "Anthropic default",
  custom: "Custom endpoint",
  otherEndpoint: "Other endpoint",
  otherThirdParty: "Other third-party config",
  notSet: "Not set (chooser)",
  notInstalled: "Not installed",
  managedByPolicy: "Managed by policy",
  error: "Error",
};

const OVERALL_LABEL: Record<Overall, string> = {
  anthropic: "Anthropic default",
  custom: "Custom endpoint",
  mixed: "Mixed",
};

const KIND_LABEL: Record<OutcomeKind, string> = {
  changed: "Changed",
  alreadyInState: "Already set",
  skipped: "Skipped",
  failed: "Failed",
};

function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

function setMsg(text: string, tone: "ok" | "warn" | "error" | "" = "") {
  const m = $("profile-msg");
  m.textContent = text;
  m.className = `msg ${tone}`;
}

// ---- Status rendering ----

let current: StatusReport | null = null;
let busy = false;

function setBusy(b: boolean) {
  busy = b;
  document.body.classList.toggle("busy", b);
  $<HTMLButtonElement>("btn-custom").disabled = b || !current?.canSwitch;
  $<HTMLButtonElement>("btn-restore").disabled = b;
}

function renderTargets(rows: TargetRow[]) {
  const list = $("targets");
  list.replaceChildren();
  // Collapse editors that are not installed into one quiet line.
  const missingEditors = rows.filter((r) => r.group === "vsCode" && r.state === "notInstalled");
  for (const r of rows) {
    if (r.group === "vsCode" && r.state === "notInstalled") continue;
    const toggle = el("input") as HTMLInputElement;
    toggle.type = "checkbox";
    toggle.checked = r.enabled;
    toggle.disabled = r.state === "notInstalled" || r.state === "managedByPolicy";
    toggle.setAttribute("aria-label", `Include ${r.label} when switching`);
    toggle.addEventListener("change", async () => {
      try {
        await invoke("set_target_enabled", { id: r.id, enabled: toggle.checked });
        await refresh();
      } catch (e) {
        toggle.checked = !toggle.checked;
        setMsg(errorText(e), "error");
      }
    });

    const info = el(
      "div",
      { cls: "target-info" },
      el("div", { cls: "target-label", text: r.label }),
      r.endpoint ? el("div", { cls: "target-endpoint", text: r.endpoint }) : null,
      r.detail ? el("div", { cls: "target-detail", text: r.detail }) : null,
      ...r.warnings.map((w) => el("div", { cls: "target-warning", text: `⚠ ${w}` })),
    );
    const chip = el("span", { cls: `chip ${r.state}`, text: STATE_LABEL[r.state] });
    list.appendChild(el("li", { cls: r.enabled ? "" : "disabled" }, toggle, info, chip));
  }
  if (missingEditors.length) {
    const names = missingEditors.map((r) => r.label.replace(" extension login prompt", "")).join(", ");
    list.appendChild(el("li", { cls: "quiet", text: `Not installed: ${names}` }));
  }
}

let profileLoaded = false;

function renderProfile(p: ProfileView | null) {
  const key = $<HTMLInputElement>("api-key");
  key.placeholder = p?.hasKey ? "Saved. Leave blank to keep the current key." : "sk-…";
  // Fill the form only once so in-progress edits are not overwritten.
  if (profileLoaded || !p) return;
  profileLoaded = true;
  $<HTMLInputElement>("base-url").value = p.baseUrl;
  $<HTMLSelectElement>("auth-scheme").value = p.authScheme;
  $<HTMLInputElement>("m-opus").value = p.claudeCodeModels.opus ?? "";
  $<HTMLInputElement>("m-sonnet").value = p.claudeCodeModels.sonnet ?? "";
  $<HTMLInputElement>("m-haiku").value = p.claudeCodeModels.haiku ?? "";
  $<HTMLInputElement>("m-default").value = p.claudeCodeModels.defaultModel ?? "";
  $("desktop-models").replaceChildren();
  for (const m of p.desktopModels) addModelRow(m);
  const hasMappings = Object.values(p.claudeCodeModels).some(Boolean) || p.desktopModels.length > 0;
  $<HTMLDetailsElement>("models").open = hasMappings;
  if (p.warnings.length) setMsg(p.warnings.join(" "), "warn");
}

function render(s: StatusReport) {
  current = s;
  const badge = $("overall");
  badge.textContent = OVERALL_LABEL[s.overall];
  badge.className = `badge ${s.overall}`;
  badge.title = s.tooltip;
  $("custom-hint").hidden = s.canSwitch;
  setBusy(busy);
  renderTargets(s.targets);
  renderProfile(s.profile);
}

async function refresh() {
  try {
    render(await invoke<StatusReport>("get_status"));
  } catch (e) {
    setMsg(`Could not read status: ${errorText(e)}`, "error");
  }
}

// ---- Operations ----

function showReport(r: OperationReport) {
  $("result").hidden = false;
  $("result-title").textContent =
    r.operation === "apply" ? "Switched to custom endpoint" : "Restored Anthropic default";
  const list = $("result-list");
  list.replaceChildren();
  // Editors that are not installed are summarised on one quiet line.
  const notInstalled = r.outcomes.filter((o) => o.kind === "skipped" && o.message === "Not installed");
  for (const o of r.outcomes.filter((o) => !notInstalled.includes(o))) {
    list.appendChild(
      el(
        "li",
        { cls: o.kind },
        el("span", { cls: `kind ${o.kind}`, text: KIND_LABEL[o.kind] }),
        el("span", { cls: "outcome-label", text: o.label }),
        o.message ? el("span", { cls: "outcome-msg", text: o.message }) : null,
      ),
    );
  }
  if (notInstalled.length) {
    const names = notInstalled.map((o) => o.label.replace(" extension login prompt", "")).join(", ");
    list.appendChild(el("li", { cls: "quiet", text: `Not installed, skipped: ${names}` }));
  }
  const fu = $("followups");
  fu.replaceChildren(...r.followUps.map((f) => el("li", { text: f })));
  $("followups-wrap").hidden = r.followUps.length === 0;
  $("restart-prompt").hidden = !r.offerDesktopRestart;
  $("result").scrollIntoView({ behavior: "smooth", block: "nearest" });
}

async function runOperation(cmd: "switch_to_custom" | "restore_default") {
  if (busy) return;
  setBusy(true);
  try {
    showReport(await invoke<OperationReport>(cmd));
  } catch (e) {
    $("result").hidden = false;
    $("result-title").textContent = "Nothing was changed";
    $("result-list").replaceChildren(el("li", { cls: "failed", text: errorText(e) }));
    $("followups-wrap").hidden = true;
    $("restart-prompt").hidden = true;
  } finally {
    setBusy(false);
    await refresh();
  }
}

async function restartDesktop() {
  const btn = $<HTMLButtonElement>("btn-restart");
  btn.disabled = true;
  btn.textContent = "Restarting…";
  try {
    const out = await invoke<Outcome[]>("restart_desktop");
    const failed = out.find((o) => o.kind === "failed");
    $("restart-prompt").hidden = true;
    $("result-list").appendChild(
      el("li", { cls: failed ? "failed" : "changed" },
        el("span", { cls: `kind ${failed ? "failed" : "changed"}`, text: failed ? "Failed" : "Restarted" }),
        el("span", { cls: "outcome-label", text: "Claude Desktop" }),
        failed?.message ? el("span", { cls: "outcome-msg", text: failed.message }) : null,
      ),
    );
  } catch (e) {
    $("result-list").appendChild(el("li", { cls: "failed", text: `Restart failed: ${errorText(e)}` }));
  } finally {
    btn.disabled = false;
    btn.textContent = "Restart Claude Desktop";
    // Give Desktop a moment to start before re-reading its state.
    setTimeout(refresh, 3000);
  }
}

// ---- Profile form ----

function addModelRow(m: DesktopModel = { name: "" }) {
  const name = el("input") as HTMLInputElement;
  name.placeholder = "Model name (e.g. claude-complex-local)";
  name.value = m.name;
  name.className = "dm-name";
  name.spellcheck = false;
  const behaves = el("input") as HTMLInputElement;
  behaves.placeholder = "Behaves as (e.g. claude-sonnet-5)";
  behaves.value = m.behavesAs ?? "";
  behaves.className = "dm-behaves";
  behaves.spellcheck = false;
  const remove = el("button", { cls: "link", text: "Remove" });
  remove.type = "button";
  const row = el("div", { cls: "dm-row" }, name, behaves, remove);
  remove.addEventListener("click", () => row.remove());
  $("desktop-models").appendChild(row);
}

function formInput() {
  const key = $<HTMLInputElement>("api-key").value.trim();
  const opt = (id: string) => $<HTMLInputElement>(id).value.trim() || undefined;
  const desktopModels: DesktopModel[] = Array.from(document.querySelectorAll<HTMLDivElement>(".dm-row"))
    .map((row) => ({
      name: row.querySelector<HTMLInputElement>(".dm-name")!.value.trim(),
      behavesAs: row.querySelector<HTMLInputElement>(".dm-behaves")!.value.trim() || undefined,
    }))
    .filter((m) => m.name);
  return {
    baseUrl: $<HTMLInputElement>("base-url").value,
    apiKey: key ? key : null,
    authScheme: $<HTMLSelectElement>("auth-scheme").value as AuthScheme,
    claudeCodeModels: {
      opus: opt("m-opus"),
      sonnet: opt("m-sonnet"),
      haiku: opt("m-haiku"),
      defaultModel: opt("m-default"),
    },
    desktopModels,
  };
}

async function saveProfile(ev: Event) {
  ev.preventDefault();
  try {
    const res = await invoke<{ baseUrl: string; warnings: string[] }>("save_profile", { input: formInput() });
    $<HTMLInputElement>("base-url").value = res.baseUrl;
    $<HTMLInputElement>("api-key").value = "";
    setMsg(res.warnings.length ? `Saved. ${res.warnings.join(" ")}` : "Saved.", res.warnings.length ? "warn" : "ok");
    await refresh();
  } catch (e) {
    setMsg(errorText(e), "error");
  }
}

async function testConnection() {
  const btn = $<HTMLButtonElement>("btn-test");
  btn.disabled = true;
  setMsg("Testing…");
  try {
    const r = await invoke<TestResult>("test_connection", { input: formInput() });
    switch (r.kind) {
      case "success":
        setMsg(`Connected. The endpoint returned ${r.models} model(s).`, "ok");
        break;
      case "authRejected":
        setMsg(`The API key was rejected (HTTP ${r.status}).`, "error");
        break;
      case "unreachable":
        setMsg(`The endpoint is unreachable: ${r.reason}`, "error");
        break;
      case "httpError":
        setMsg(`The endpoint answered with HTTP ${r.status}.`, "warn");
        break;
    }
  } catch (e) {
    setMsg(errorText(e), "error");
  } finally {
    btn.disabled = false;
  }
}

// ---- Wiring ----

window.addEventListener("DOMContentLoaded", async () => {
  $("btn-custom").addEventListener("click", () => runOperation("switch_to_custom"));
  $("btn-restore").addEventListener("click", () => runOperation("restore_default"));
  $("btn-refresh").addEventListener("click", refresh);
  $("result-close").addEventListener("click", () => ($("result").hidden = true));
  $("btn-restart").addEventListener("click", restartDesktop);
  $("btn-restart-later").addEventListener("click", () => ($("restart-prompt").hidden = true));
  $("profile-form").addEventListener("submit", saveProfile);
  $("btn-test").addEventListener("click", testConnection);
  $("btn-add-model").addEventListener("click", () => addModelRow());
  $("btn-reveal").addEventListener("click", () => {
    const key = $<HTMLInputElement>("api-key");
    const show = key.type === "password";
    key.type = show ? "text" : "password";
    $("btn-reveal").textContent = show ? "Hide" : "Show";
    $("btn-reveal").setAttribute("aria-pressed", String(show));
  });
  $("btn-backups").addEventListener("click", () => invoke("open_backups").catch((e) => setMsg(errorText(e), "error")));

  const auto = $<HTMLInputElement>("autostart");
  auto.checked = await invoke<boolean>("get_autostart");
  auto.addEventListener("change", async () => {
    try {
      await invoke("set_autostart", { enabled: auto.checked });
    } catch (e) {
      auto.checked = !auto.checked;
      setMsg(errorText(e), "error");
    }
  });

  // Tray-initiated operations report here.
  await listen<OperationReport | { error: string }>("operation-finished", async (ev) => {
    if ("error" in ev.payload) {
      $("result").hidden = false;
      $("result-title").textContent = "Nothing was changed";
      $("result-list").replaceChildren(el("li", { cls: "failed", text: ev.payload.error }));
    } else {
      showReport(ev.payload);
    }
    await refresh();
  });

  // Re-read state whenever the window comes back into view.
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) refresh();
  });
  window.addEventListener("focus", refresh);

  await refresh();
});
