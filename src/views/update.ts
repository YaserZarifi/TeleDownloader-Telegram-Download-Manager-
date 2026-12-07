/** Checks GitHub's public release feed and lets the user choose what to do. */

import { getVersion } from "@tauri-apps/api/app";
import { getLatestRelease, isDemo, openUrl } from "../lib/ipc";
import { icon } from "../lib/icons";
import { el, modal, toast } from "../lib/ui";

const RELEASES_PAGE = "https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/releases/latest";
const SKIPPED_VERSION_KEY = "telewire.update.skipped-version";
const SNOOZE_KEY = "telewire.update.snooze-until";
const SESSION_PREFIX = "telewire.update.prompted.";
const AUTO_CHECK_INTERVAL = 12 * 60 * 60 * 1000;
const SNOOZE_DURATION = 24 * 60 * 60 * 1000;

interface GitHubRelease {
  tag_name: string;
  name: string | null;
  body: string | null;
  html_url: string;
}

interface UpdateInfo {
  currentVersion: string;
  version: string;
  title: string;
  notes: string;
  url: string;
}

let started = false;
let lastAutomaticCheck = 0;
let releaseRequest: Promise<UpdateInfo | null> | null = null;
let activePromptVersion: string | null = null;

function parseVersion(value: string): [number, number, number] | null {
  const match = /^v?(\d+)\.(\d+)\.(\d+)$/.exec(value.trim());
  if (!match) return null;
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

function isNewer(candidate: string, current: string): boolean {
  const next = parseVersion(candidate);
  const installed = parseVersion(current);
  if (!next || !installed) return false;
  for (let i = 0; i < next.length; i++) {
    if (next[i] !== installed[i]) return next[i] > installed[i];
  }
  return false;
}

async function fetchLatestRelease(): Promise<UpdateInfo | null> {
  if (releaseRequest) return releaseRequest;

  releaseRequest = (async () => {
    const currentVersion = await getVersion();
    const release = (await getLatestRelease()) as GitHubRelease;
    const url = new URL(release.html_url);
    if (url.origin !== "https://github.com") throw new Error("Unexpected release URL");

    const version = release.tag_name.replace(/^v/, "");
    if (!isNewer(version, currentVersion)) return null;

    return {
      currentVersion,
      version,
      title: release.name?.trim() || `TeleWire ${version}`,
      notes: release.body?.trim() || "No release notes were provided.",
      url: url.toString(),
    };
  })();

  try {
    return await releaseRequest;
  } finally {
    releaseRequest = null;
  }
}

function updateCheckFailure(_error: unknown): string {
  return "TeleWire couldn’t reach GitHub’s update services. You can still open the releases page in your browser.";
}

function showUpdateCheckFailure(error: unknown): void {
  const open = el("button.btn.btn-primary", { type: "button" }, "Open GitHub releases") as HTMLButtonElement;
  const closeButton = el("button.btn.btn-ghost", { type: "button" }, "Close") as HTMLButtonElement;
  const retry = el("button.btn.btn-ghost", { type: "button" }, "Try again") as HTMLButtonElement;
  const body = el("div", {}, [
    el("div.modal-head", {}, [
      el("span.update-icon", { html: icon("alert", 20) }),
      el("div.modal-title", {}, [
        el("h2", { id: "update-check-error-title" }, "Couldn’t check for updates"),
        el("p.field-hint", {}, updateCheckFailure(error)),
      ]),
    ]),
    el("div.modal-foot.update-actions", {}, [closeButton, retry, open]),
  ]);
  const close = modal(body, { labelledBy: "update-check-error-title" });
  closeButton.addEventListener("click", close);
  retry.addEventListener("click", () => {
    close();
    void checkForUpdates(true);
  });
  open.addEventListener("click", () => {
    close();
    void openUrl(RELEASES_PAGE).catch(() => toast("Couldn’t open the GitHub releases page.", "error"));
  });
}

function showUpdate(update: UpdateInfo): void {
  if (activePromptVersion !== null) return;
  activePromptVersion = update.version;
  let suppressUntilNextSession = true;

  const later = el("button.btn.btn-ghost", { type: "button" }, "Remind me tomorrow") as HTMLButtonElement;
  const skip = el("button.btn.btn-ghost", { type: "button" }, "Skip this version") as HTMLButtonElement;
  const viewRelease = el(
    "button.btn.btn-primary",
    { type: "button" },
    [el("span", { html: icon("external", 14) }), el("span", {}, "View release on GitHub")]
  ) as HTMLButtonElement;

  const body = el("div", {}, [
    el("div.modal-head", {}, [
      el("span.update-icon", { html: icon("download", 20) }),
      el("div.modal-title", {}, [
        el("h2", { id: "update-title" }, "A TeleWire update is available"),
        el("p.field-hint", {}, `${update.title} · ${update.currentVersion} → ${update.version}`),
      ]),
    ]),
    el("h3.update-notes-heading", {}, "What’s new"),
    el("div.update-notes.selectable", { role: "region", "aria-label": "Release notes" }, update.notes),
    el("p.field-hint.update-source", {}, "The update is hosted on GitHub. TeleWire will not download or install it until you choose the release."),
    el("div.modal-foot.update-actions", {}, [skip, later, viewRelease]),
  ]);

  const close = modal(body, {
    labelledBy: "update-title",
    onClose: () => {
      activePromptVersion = null;
      if (suppressUntilNextSession) {
        sessionStorage.setItem(`${SESSION_PREFIX}${update.version}`, "1");
      }
    },
  });

  later.addEventListener("click", () => {
    suppressUntilNextSession = false;
    localStorage.setItem(SNOOZE_KEY, String(Date.now() + SNOOZE_DURATION));
    close();
  });
  skip.addEventListener("click", () => {
    localStorage.setItem(SKIPPED_VERSION_KEY, update.version);
    close();
  });
  viewRelease.addEventListener("click", () => {
    close();
    void openUrl(update.url).catch(() => toast("Couldn’t open the GitHub release page.", "error"));
  });
}

/** Check now from Settings, or silently check during normal app use. */
export async function checkForUpdates(manual = false): Promise<void> {
  if (isDemo()) {
    if (manual) toast("Update checks are available in the installed TeleWire app.", "info");
    return;
  }
  if (!navigator.onLine) {
    if (manual) toast("You’re offline. Connect to the internet and try again.", "info");
    return;
  }

  try {
    const update = await fetchLatestRelease();
    if (!update) {
      if (manual) toast("TeleWire is up to date.", "ok");
      return;
    }

    if (localStorage.getItem(SKIPPED_VERSION_KEY) === update.version) {
      if (manual) toast(`You chose to skip TeleWire ${update.version}.`, "info");
      return;
    }
    if (!manual && Date.now() < Number(localStorage.getItem(SNOOZE_KEY) ?? 0)) return;
    if (!manual && sessionStorage.getItem(`${SESSION_PREFIX}${update.version}`)) return;
    showUpdate(update);
  } catch (error) {
    if (manual) showUpdateCheckFailure(error);
  }
}

/** Check at launch, when connectivity returns, and periodically while open. */
export function startUpdateChecks(): void {
  if (started || isDemo()) return;
  started = true;

  const checkAutomatically = () => {
    if (!navigator.onLine || Date.now() - lastAutomaticCheck < AUTO_CHECK_INTERVAL) return;
    lastAutomaticCheck = Date.now();
    void checkForUpdates();
  };

  window.addEventListener("online", () => {
    lastAutomaticCheck = 0;
    checkAutomatically();
  });
  window.setInterval(checkAutomatically, AUTO_CHECK_INTERVAL);
  checkAutomatically();
}
