import { toCanvas } from "qrcode";
import type { AuthState } from "../lib/types";
import * as ipc from "../lib/ipc";
import { icon } from "../lib/icons";
import { el } from "../lib/ui";

export interface LoginView {
  el: HTMLElement;
  setState(state: AuthState): void;
}

const STEPS = ["needs_phone", "needs_code", "needs_password"] as const;

export function createLogin(opts: { onAuthenticated: (state: AuthState) => void }): LoginView {
  const root = el("div.auth");
  const card = el("div.auth-card.panel");
  root.append(card);

  let busy = false;
  let stopQr: (() => void) | undefined;

  /* ---------- shared chrome ---------------------------------------------- */

  const brand = (title: string, blurb: string) =>
    el("div.auth-brand", {}, [
      el("span", { html: icon("wire", 30) }),
      el("h1", {}, title),
      el("p", {}, blurb),
    ]);

  /** The step rail is honest about progress: 2FA only appears once Telegram
   *  actually asks for it, so the track doesn't promise a step that may
   *  never come. */
  const stepRail = (stage: string) => {
    const visible = STEPS.filter(
      (s) => s !== "needs_password" || stage === "needs_password"
    );
    const idx = visible.indexOf(stage as (typeof STEPS)[number]);
    return el(
      "div.auth-steps",
      { role: "progressbar", "aria-valuenow": idx + 1, "aria-valuemin": 1, "aria-valuemax": visible.length, "aria-label": `Sign-in step ${idx + 1} of ${visible.length}` },
      visible.map((_, i) =>
        el("span.auth-step", {
          "data-done": i < idx ? "true" : "false",
          "data-current": i === idx ? "true" : "false",
        })
      )
    );
  };

  /** Errors live next to the field that caused them, never only at the top. */
  const errorSlot = () => el("div", { role: "alert", "aria-live": "assertive" });

  function showError(slot: HTMLElement, message: string): void {
    slot.replaceChildren(
      el("p.field-error", {}, [el("span", { html: icon("alert", 14) }), el("span.selectable", {}, message)])
    );
  }

  /** Runs a backend call with a single in-flight guard, a busy label on the
   *  submit button, and inline error reporting. */
  async function submit(
    button: HTMLButtonElement,
    slot: HTMLElement,
    label: string,
    fn: () => Promise<AuthState>
  ): Promise<void> {
    if (busy) return;
    busy = true;
    const original = button.textContent;
    button.disabled = true;
    button.textContent = label;
    slot.replaceChildren();
    try {
      const next = await fn();
      if (next.stage === "error") {
        showError(slot, next.message);
      } else {
        setState(next);
        if (next.stage === "ready") opts.onAuthenticated(next);
      }
    } catch (e) {
      showError(slot, e instanceof Error ? e.message : String(e));
    } finally {
      busy = false;
      button.disabled = false;
      button.textContent = original;
    }
  }

  /* ---------- phone and QR sign-in --------------------------------------- */

  function phoneScreen(): HTMLElement {
    const slot = errorSlot();
    const phone = el("input.input", {
      id: "phone",
      type: "tel",
      autocomplete: "tel",
      placeholder: "+1 555 0100",
    }) as HTMLInputElement;
    const go = el("button.btn.btn-primary", { type: "submit" }, "Send code") as HTMLButtonElement;
    const qr = el("button.btn.btn-ghost", { type: "button" }, "Sign in with QR code");
    qr.addEventListener("click", () => {
      if (!busy) card.replaceChildren(qrScreen());
    });

    const form = el("form.auth-form", { novalidate: true }, [
      el("div.field", {}, [
        el("label", { for: "phone" }, "Phone number"),
        phone,
        el("p.field-hint", {}, "Include the country code. Telegram will send a login code to your other devices."),
      ]),
      slot,
      go,
      qr,
    ]);

    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const number = phone.value.replace(/[\s()-]/g, "");
      if (!/^\+?[1-9]\d{5,14}$/.test(number)) {
        phone.setAttribute("aria-invalid", "true");
        showError(slot, "That doesn't look like a phone number with a country code.");
        phone.focus();
        return;
      }
      phone.removeAttribute("aria-invalid");
      const international = number.startsWith("+") ? number : "+" + number;
      void submit(go, slot, "Sending…", () => ipc.loginStart(international));
    });

    return el("div", {}, [
      brand("Sign in to TeleWire", "Use your Telegram phone number or scan a QR code."),
      stepRail("needs_phone"),
      form,
    ]);
  }

  function qrScreen(): HTMLElement {
    const slot = errorSlot();
    const canvas = el("canvas.auth-qr-code", {
      role: "img",
      "aria-label": "Telegram sign-in QR code",
      hidden: true,
    }) as HTMLCanvasElement;
    const status = el("p.field-hint", { role: "status" }, "Getting a QR code…");
    const retry = el("button.btn", { type: "button", hidden: true }, "Try again") as HTMLButtonElement;
    const back = el("button.btn.btn-ghost", { type: "button" }, "Sign in with phone number") as HTMLButtonElement;
    const demo = ipc.isDemo();
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    let shown = "";
    stopQr = () => {
      active = false;
      clearTimeout(timer);
      canvas.hidden = true;
    };

    async function refresh(): Promise<void> {
      try {
        const next = await ipc.loginQr();
        if (!active) return;
        if (next.kind === "state") {
          setState(next.state);
          if (next.state.stage === "ready") opts.onAuthenticated(next.state);
          return;
        }
        if (shown !== next.url) {
          await toCanvas(canvas, next.url, { width: 224, margin: 4, errorCorrectionLevel: "M" });
          if (!active) return;
          shown = next.url;
          canvas.hidden = false;
          status.textContent = demo ? "Preview QR code" : "Waiting for you to scan the code…";
        }
        if (!demo) {
          timer = setTimeout(() => {
            if (next.expires_at * 1000 <= Date.now()) {
              canvas.hidden = true;
              status.textContent = "Refreshing QR code…";
            }
            void refresh();
          }, 1000);
        }
      } catch (error) {
        if (!active) return;
        canvas.hidden = true;
        shown = "";
        status.textContent = "";
        showError(slot, error instanceof Error ? error.message : String(error));
        retry.hidden = false;
      }
    }

    retry.addEventListener("click", () => {
      retry.hidden = true;
      slot.replaceChildren();
      status.textContent = "Getting a QR code…";
      void refresh();
    });
    back.addEventListener("click", () => {
      stopQr?.();
      retry.hidden = true;
      status.textContent = "";
      void submit(back, slot, "Switching…", ipc.loginCancel);
    });
    void refresh();
    queueMicrotask(() => back.focus());

    return el("div", {}, [
      brand("Sign in with QR code", demo
        ? "Open the desktop app to sign in by scanning a Telegram QR code."
        : "On your phone, open Telegram and go to Settings → Devices → Link Desktop Device."),
      el("div.auth-form", {}, [canvas, status, slot, retry, back]),
    ]);
  }

  /* ---------- login code -------------------------------------------------- */

  function codeScreen(phoneNumber: string): HTMLElement {
    const slot = errorSlot();
    const code = el("input.input", {
      id: "login-code",
      type: "text",
      autocomplete: "one-time-code",
      autocapitalize: "none",
      spellcheck: "false",
    }) as HTMLInputElement;
    const go = el("button.btn.btn-primary", { type: "submit" }, "Verify") as HTMLButtonElement;
    const back = el("button.btn.btn-ghost", { type: "button" }, "Choose another sign-in method") as HTMLButtonElement;
    const form = el("form.auth-form", {}, [
      el("div.field", {}, [
        el("label", { for: "login-code" }, "Login code"),
        code,
        el("p.field-hint", {}, `Check Telegram for the code sent to ${phoneNumber}.`),
      ]),
      slot,
      go,
      back,
    ]);
    back.addEventListener("click", () => void submit(back, slot, "Switching…", ipc.loginCancel));
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      const value = code.value.trim();
      if (!value) {
        showError(slot, "Enter the login code Telegram sent you.");
        code.focus();
        return;
      }
      void submit(go, slot, "Verifying…", () => ipc.loginSubmitCode(value));
    });
    queueMicrotask(() => code.focus());

    return el("div", {}, [
      brand("Enter your login code", "Use the code Telegram sent to your account."),
      stepRail("needs_code"),
      form,
    ]);
  }

  /* ---------- two-step verification --------------------------------------- */

  function passwordScreen(hint: string | null): HTMLElement {
    const slot = errorSlot();
    const pw = el("input.input", {
      id: "twofa",
      type: "password",
      autocomplete: "current-password",
      placeholder: "Your cloud password",
    }) as HTMLInputElement;
    const go = el("button.btn.btn-primary", { type: "submit" }, "Unlock") as HTMLButtonElement;
    const back = el("button.btn.btn-ghost", { type: "button" }, "Choose another sign-in method") as HTMLButtonElement;
    back.addEventListener("click", () => void submit(back, slot, "Switching…", ipc.loginCancel));

    const form = el("form.auth-form", { novalidate: true }, [
      el("div.field", {}, [
        el("label", { for: "twofa" }, "Two-factor password"),
        pw,
        hint
          ? el("p.field-hint", {}, `Hint: ${hint}`)
          : el("p.field-hint", {}, "This is your Telegram cloud password, not the login code."),
      ]),
      slot,
      go,
      back,
    ]);

    form.addEventListener("submit", (e) => {
      e.preventDefault();
      if (!pw.value) {
        showError(slot, "Enter your two-factor password.");
        pw.focus();
        return;
      }
      void submit(go, slot, "Checking…", () => ipc.loginSubmitPassword(pw.value));
    });

    queueMicrotask(() => pw.focus());

    return el("div", {}, [
      brand("TWO-FACTOR", "Your account has a cloud password enabled."),
      stepRail("needs_password"),
      form,
    ]);
  }

  /* ---------- render ------------------------------------------------------ */

  function setState(state: AuthState): void {
    stopQr?.();
    stopQr = undefined;
    switch (state.stage) {
      case "missing_app_credentials":
        card.replaceChildren(brand("Telegram sign-in unavailable", "Install an official TeleWire release to sign in."));
        break;
      case "needs_phone":
        card.replaceChildren(phoneScreen());
        break;
      case "needs_code":
        card.replaceChildren(codeScreen(state.phone));
        break;
      case "needs_password":
        card.replaceChildren(passwordScreen(state.hint));
        break;
      case "error":
        // A hard error with nowhere to go: show it and offer a clean restart.
        card.replaceChildren(
          el("div", {}, [
            brand("CONNECTION FAILED", "TeleWire couldn't reach Telegram."),
            el("p.field-error.selectable", {}, state.message),
            (() => {
              const b = el("button.btn.btn-primary", { type: "button" }, "Try again") as HTMLButtonElement;
              const slot = errorSlot();
              b.addEventListener("click", () => void submit(b, slot, "Connecting…", ipc.getAuthState));
              return el("div.auth-form", {}, [slot, b]);
            })(),
          ])
        );
        break;
      case "ready":
        break;
    }
    // Move focus to the first field of the new step so keyboard users aren't
    // stranded at the top of the document after each transition.
    if (state.stage !== "needs_code" && state.stage !== "needs_password") {
      queueMicrotask(() => card.querySelector<HTMLElement>("input")?.focus());
    }
  }

  return {
    el: root,
    setState,
  };
}
