export function escapeHtml(text: string): string {
  const div = document.createElement("div");
  div.textContent = text;
  return div.innerHTML;
}

export interface ModalOptions {
  title: string;
  bodyHtml: string;
  footerHtml?: string;
  wide?: boolean;
  closable?: boolean;
  onClose?: () => void;
  formId?: string;
}

export interface ConfirmModalOptions {
  title: string;
  messageHtml: string;
  confirmLabel: string;
  confirmClass?: string;
  onConfirm: () => Promise<void> | void;
}

export class ModalHost {
  private root: HTMLElement;
  private closeCallback: (() => void) | null = null;
  private authOpen = false;

  constructor(root: HTMLElement) {
    this.root = root;
  }

  get isAuthModalOpen(): boolean {
    return this.authOpen;
  }

  setAuthModalOpen(open: boolean): void {
    this.authOpen = open;
  }

  close(): void {
    this.root.innerHTML = "";
    this.authOpen = false;
    const cb = this.closeCallback;
    this.closeCallback = null;
    cb?.();
  }

  openModal(options: ModalOptions): HTMLElement {
    const closable = options.closable ?? true;
    const cardClass = options.wide ? "modal-card wide" : "modal-card";
    const closeBtn = closable
      ? `<button type="button" class="ghost" id="modal-close">×</button>`
      : "";
    const footer = options.footerHtml
      ? `<div class="modal-footer">${options.footerHtml}</div>`
      : "";
    const inner = `
      <div class="modal-body">${options.bodyHtml}</div>
      ${footer}
    `;
    const wrapped = options.formId
      ? `<form id="${escapeHtml(options.formId)}">${inner}</form>`
      : inner;

    this.root.innerHTML = `
      <div class="modal-backdrop">
        <div class="${cardClass}">
          <div class="modal-header">
            <span>${escapeHtml(options.title)}</span>
            ${closeBtn}
          </div>
          ${wrapped}
        </div>
      </div>
    `;

    this.closeCallback = options.onClose ?? null;
    document.getElementById("modal-close")?.addEventListener("click", () => {
      this.close();
    });
    document.getElementById("modal-cancel")?.addEventListener("click", () => {
      this.close();
    });

    return this.root;
  }

  confirmModal(options: ConfirmModalOptions): void {
    const btnClass = options.confirmClass ?? "danger";
    this.openModal({
      title: options.title,
      bodyHtml: `<div>${options.messageHtml}</div>`,
      footerHtml: `
        <button type="button" id="modal-cancel">Cancel</button>
        <button type="button" id="modal-confirm" class="${escapeHtml(btnClass)}">${escapeHtml(options.confirmLabel)}</button>
      `,
    });
    document.getElementById("modal-confirm")?.addEventListener("click", () => {
      void options.onConfirm();
    });
  }
}
