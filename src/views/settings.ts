/**
 * Settings modal.
 *
 * The concurrency controls are deliberately visible rather than buried: §11
 * treats respectful rate limiting as a user-facing concern, because this runs
 * on a real personal account and an over-eager worker count is what gets a
 * person flood-waited. The copy says so plainly instead of presenting the
 * numbers as free performance.
 */

import type { Settings } from "../lib/types";
import * as ipc from "../lib/ipc";
import { icon } from "../lib/icons";
import { el, modal, toast } from "../lib/ui";
import { checkForUpdates } from "./update";

/** External link that opens in the OS browser, never inside the webview. */
function extLink(label: string, url: string): HTMLElement {
  const a = el("button.credit-link", { type: "button", title: url }, [
    el("span", {}, label),
    el("span", { html: icon("external", 12) }),
  ]);
  a.addEventListener("click", () => {
    ipc.openUrl(url).catch(() => toast(`Couldn't open ${url}`, "error"));
  });
  return a;
}

function creditsBlock(onCheckUpdates: () => void): HTMLElement {
  const checkUpdates = el("button.btn.btn-ghost", { type: "button" }, "Check for updates") as HTMLButtonElement;
  checkUpdates.addEventListener("click", onCheckUpdates);
  return el("div.credits", {}, [
    el("div.eyebrow", {}, "About"),
    el("p.credit-line", {}, [
      el("span", {}, "TeleWire — built by "),
      el("b", {}, "Yaser Zarifi"),
      el("span", {}, ". MIT licensed, no telemetry, no server."),
    ]),
    el("div.credit-links", {}, [
      extLink("Project repository", "https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-"),
      extLink("GitHub", "https://github.com/YaserZarifi"),
      extLink("LinkedIn", "https://www.linkedin.com/in/mohammad-yaser-zarifi/"),
    ]),
    checkUpdates,
  ]);
}

export function openSettings(current: Settings, onSaved: (next: Settings) => void): void {
  const draft: Settings = { ...current };

  const rootPath = el("input.input", {
    id: "dl-root",
    type: "text",
    value: draft.download_root,
    spellcheck: "false",
  }) as HTMLInputElement;

  const browse = el(
    "button.btn",
    { type: "button" },
    [el("span", { html: icon("folder", 15) }), el("span", {}, "Browse")]
  ) as HTMLButtonElement;
  browse.addEventListener("click", async () => {
    try {
      const picked = await ipc.pickDirectory();
      if (picked) rootPath.value = picked;
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
    }
  });

  const workers = el("input", {
    id: "max-workers",
    type: "range",
    min: "1",
    max: "16",
    step: "1",
    value: String(draft.max_workers),
  }) as HTMLInputElement;
  const workersOut = el("output.mono", { for: "max-workers" }, String(draft.max_workers));
  workers.addEventListener("input", () => (workersOut.textContent = workers.value));

  const jobs = el("input", {
    id: "max-jobs",
    type: "range",
    min: "1",
    max: "8",
    step: "1",
    value: String(draft.max_concurrent_jobs),
  }) as HTMLInputElement;
  const jobsOut = el("output.mono", { for: "max-jobs" }, String(draft.max_concurrent_jobs));
  jobs.addEventListener("input", () => (jobsOut.textContent = jobs.value));

  const adaptive = el("input", { type: "checkbox", checked: draft.adaptive }) as HTMLInputElement;
  const organization = el("select#folder-organization", {}, [
    el("option", { value: "flat" }, "Flat destination"),
    el("option", { value: "by_channel" }, "Organised by channel"),
    el("option", { value: "by_file_type" }, "Organised by file type"),
  ]) as HTMLSelectElement;
  organization.value = draft.folder_organization ?? "by_channel";
  const tileAspect = el("select#tile-aspect", {}, [
    el("option", { value: "poster" }, "Poster shaped"),
    el("option", { value: "wide" }, "Wide"),
  ]) as HTMLSelectElement;
  tileAspect.value = draft.tile_aspect ?? "poster";
  const undownloadedFirst = el("input", {
    id: "undownloaded-first",
    type: "checkbox",
    checked: draft.undownloaded_first ?? true,
  }) as HTMLInputElement;

  const row = (label: string, control: HTMLElement, out: HTMLElement, hint: string) =>
    el("div.field", {}, [
      el("label", { for: control.id }, [
        el("span", {}, label),
        el("span", { style: "float:right" }, [out]),
      ]),
      control,
      el("p.field-hint", {}, hint),
    ]);

  const save = el("button.btn.btn-primary", { type: "button" }, "Save") as HTMLButtonElement;
  const cancel = el("button.btn.btn-ghost", { type: "button" }, "Cancel") as HTMLButtonElement;

  const body = el("div", {}, [
    el("div.modal-head", {}, [
      el("span", { html: icon("settings", 18) }),
      el("div.modal-title", {}, [
        el("h2", { id: "settings-title" }, "Settings"),
        el("p.field-hint", {}, "Stored locally. Nothing here is ever transmitted."),
      ]),
    ]),

    el("div.auth-form", {}, [
      el("div.field", {}, [
        el("label", { for: "dl-root" }, "Download folder"),
        el("div", { style: "display:flex; gap:8px" }, [rootPath, browse]),
        el("p.field-hint", {}, "Choose how downloaded files are arranged below this folder."),
      ]),

      el("div.field", {}, [
        el("label", { for: "folder-organization" }, "Organise downloads"),
        organization,
        el("p.field-hint", {}, "Flat keeps files in one folder. Channel adds channel and month folders. File type sorts into Videos, Audio, Images and Documents."),
      ]),
      el("div.field", {}, [
        el("label", { for: "tile-aspect" }, "Browser tile shape"),
        tileAspect,
        el("p.field-hint", {}, "Choose poster-shaped or wide previews in grid view."),
      ]),
      el("label.switch", {}, [
        undownloadedFirst,
        el("span", {}, [
          el("div", {}, "Show undownloaded files first"),
          el("div.field-hint", {}, "Queued files follow their download priority, other undownloaded files come next, and completed files go last in Library. Active progress stays in Transfers."),
        ]),
      ]),

      row(
        "Maximum connections per file",
        workers,
        workersOut,
        "More parallel range-fetches per file. Higher is faster up to a point, then Telegram starts issuing flood-waits — 8 is a sane ceiling for a personal account."
      ),

      el("label.switch", {}, [
        adaptive,
        el("span", {}, [
          el("div", {}, "Adaptive concurrency"),
          el("div.field-hint", {}, "Tune the connection count from measured throughput instead of pinning it to the maximum. Leave this on unless you are benchmarking."),
        ]),
      ]),

      row(
        "Files downloading at once",
        jobs,
        jobsOut,
        "Separate from connections-per-file. Three simultaneous files at eight connections each is already twenty-four open range-fetches."
      ),
    ]),

    creditsBlock(() => {
      close();
      void checkForUpdates(true);
    }),

    el("div.modal-foot", {}, [cancel, save]),
  ]);

  const close = modal(body, { labelledBy: "settings-title" });
  cancel.addEventListener("click", close);

  save.addEventListener("click", async () => {
    const next: Settings = {
      download_root: rootPath.value.trim() || current.download_root,
      max_workers: Number(workers.value),
      max_concurrent_jobs: Number(jobs.value),
      adaptive: adaptive.checked,
      folder_organization: organization.value as Settings["folder_organization"],
      tile_aspect: tileAspect.value as Settings["tile_aspect"],
      undownloaded_first: undownloadedFirst.checked,
    };
    save.disabled = true;
    save.textContent = "Saving…";
    try {
      const saved = await ipc.setSettings(next);
      onSaved(saved);
      close();
      toast("Settings saved.", "ok");
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
      save.disabled = false;
      save.textContent = "Save";
    }
  });
}
