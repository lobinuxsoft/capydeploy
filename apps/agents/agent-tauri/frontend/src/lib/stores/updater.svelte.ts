// Shared update state for the banner and the manual "Check for updates" button.
// The Rust side (capydeploy-updater) picks the right asset, verifies its
// SHA-256, replaces the app and restarts it.
//
// Automatic checks run 3 s after start and every 6 h and stay silent unless a
// newer version exists. Manual checks always report a result and show the
// banner again even if that version was dismissed before.
import { listen } from '@tauri-apps/api/event';
import { CheckForUpdate, InstallUpdate } from '$lib/wailsjs';
import type { UpdateInfo, UpdateProgress } from '$lib/types';

const FIRST_CHECK_DELAY_MS = 3_000;
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;
const DISMISSED_KEY = 'capydeploy:update-dismissed';

/** What the banner shows. */
export type BannerPhase = 'idle' | 'available' | 'installing' | 'restarting' | 'error';

/** Result of the last manual check, shown next to the button. */
export type ManualCheckState =
	| 'idle'
	| 'checking'
	| 'up-to-date'
	| 'available'
	| 'unsupported'
	| 'error';

class UpdaterStore {
	phase = $state<BannerPhase>('idle');
	update = $state<UpdateInfo | null>(null);
	downloaded = $state(0);
	total = $state<number | null>(null);
	errorMessage = $state('');

	manualState = $state<ManualCheckState>('idle');
	manualMessage = $state('');
	currentVersion = $state('');
	lastChecked = $state<Date | null>(null);

	get busy(): boolean {
		return this.phase === 'installing' || this.phase === 'restarting';
	}

	/** Silent background check: only surfaces a newer, non-dismissed version. */
	async autoCheck() {
		if (this.busy || this.manualState === 'checking') return;
		try {
			const status = await CheckForUpdate();
			this.currentVersion = status.currentVersion;
			this.lastChecked = new Date();
			if (!status.supported || !status.update) {
				if (this.phase === 'available') this.phase = 'idle';
				return;
			}
			if (localStorage.getItem(DISMISSED_KEY) === status.update.latestVersion) return;
			this.update = status.update;
			this.phase = 'available';
		} catch (e) {
			// Offline or rate-limited: try again on the next interval.
			console.warn('Update check failed:', e);
		}
	}

	/** Check requested by the user: always ends with a visible result. */
	async manualCheck() {
		if (this.busy || this.manualState === 'checking') return;
		this.manualState = 'checking';
		this.manualMessage = '';
		try {
			const status = await CheckForUpdate();
			this.currentVersion = status.currentVersion;
			this.lastChecked = new Date();
			if (!status.supported) {
				this.manualState = 'unsupported';
				this.manualMessage = status.unsupportedReason ?? 'This build cannot update itself.';
				return;
			}
			if (!status.update) {
				if (this.phase === 'available') this.phase = 'idle';
				this.manualState = 'up-to-date';
				return;
			}
			// The user asked, so show it even if this version was dismissed.
			localStorage.removeItem(DISMISSED_KEY);
			this.update = status.update;
			this.phase = 'available';
			this.manualState = 'available';
		} catch (e) {
			console.warn('Update check failed:', e);
			this.manualState = 'error';
			this.manualMessage = String(e);
		}
	}

	async install() {
		if (!this.update || this.busy) return;
		this.phase = 'installing';
		this.downloaded = 0;
		this.total = this.update.size || null;
		this.errorMessage = '';
		try {
			await InstallUpdate();
			this.phase = 'restarting';
		} catch (e) {
			this.errorMessage = String(e);
			this.phase = 'error';
		}
	}

	dismiss() {
		if (this.update) localStorage.setItem(DISMISSED_KEY, this.update.latestVersion);
		this.phase = 'idle';
	}

	/** Starts progress events and periodic checks. Returns a cleanup function. */
	start(): () => void {
		const unlisten = listen<UpdateProgress>('update:progress', (event) => {
			this.downloaded = event.payload.downloaded;
			if (event.payload.total) this.total = event.payload.total;
		});
		const first = setTimeout(() => this.autoCheck(), FIRST_CHECK_DELAY_MS);
		const interval = setInterval(() => this.autoCheck(), CHECK_INTERVAL_MS);
		return () => {
			clearTimeout(first);
			clearInterval(interval);
			unlisten.then((fn) => fn());
		};
	}
}

export const updater = new UpdaterStore();
