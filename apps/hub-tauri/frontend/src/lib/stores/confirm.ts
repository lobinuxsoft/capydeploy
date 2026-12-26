import { writable } from 'svelte/store';

export interface ConfirmRequest {
	title: string;
	message: string;
	/** Label of the button that goes ahead. */
	action: string;
}

interface PendingConfirm extends ConfirmRequest {
	resolve: (ok: boolean) => void;
}

/** The question on screen, shown by ConfirmDialog in the root layout. */
export const pendingConfirm = writable<PendingConfirm | null>(null);

/**
 * Asks before doing something that can't be undone.
 *
 * Don't use `window.confirm()`: the Tauri dialog plugin replaces it with an
 * async version, so `if (!confirm(...)) return` never returns and the action
 * runs without waiting for an answer.
 */
export function askConfirm(request: ConfirmRequest): Promise<boolean> {
	return new Promise((resolve) => {
		pendingConfirm.update((previous) => {
			previous?.resolve(false);
			return { ...request, resolve };
		});
	});
}

export function answerConfirm(ok: boolean) {
	pendingConfirm.update((pending) => {
		pending?.resolve(ok);
		return null;
	});
}
