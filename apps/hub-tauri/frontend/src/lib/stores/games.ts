import { writable } from 'svelte/store';
import type { GameSetup, UploadProgress } from '$lib/types';

function createGameSetupsStore() {
	const { subscribe, set, update } = writable<GameSetup[]>([]);

	return {
		subscribe,
		set,
		update
	};
}

export const gameSetups = createGameSetupsStore();

export const uploadProgress = writable<UploadProgress | null>(null);
