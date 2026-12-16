import { derived, writable } from 'svelte/store';
import type { ConnectionStatus, SshStatus } from '$lib/types';

function createConnectionStore() {
	const { subscribe, set, update } = writable<ConnectionStatus>({
		connected: false,
		agentId: '',
		agentName: '',
		platform: '',
		host: '',
		port: 0,
		ips: [],
		supportedImageFormats: [],
		capabilities: []
	});

	return {
		subscribe,
		set,
		update,
		reset: () => set({
			connected: false,
			agentId: '',
			agentName: '',
			platform: '',
			host: '',
			port: 0,
			ips: [],
			supportedImageFormats: [],
			capabilities: []
		})
	};
}

export const connectionStatus = createConnectionStore();

/** SSH device selected as deploy target (null when none). */
export const sshDevice = writable<SshStatus | null>(null);

/** True when there is somewhere to deploy: an Agent or an SSH device. */
export const targetConnected = derived(
	[connectionStatus, sshDevice],
	([$status, $ssh]) => $status.connected || $ssh !== null
);
