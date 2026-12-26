<script lang="ts">
	// SSH devices: deploy without an Agent on the handheld (SFTP + Steam's
	// debugger through an SSH tunnel). Default path for YaguareteOS.
	import { Button, Dialog, Input } from '$lib/components/ui';
	import { sshDevice } from '$lib/stores/connection';
	import { toast } from '$lib/stores/toast';
	import type { SshDevice, SshConnectResult, SshSteamState } from '$lib/types';
	import { Terminal, LogIn, LogOut, Plus, Pencil, Trash2, Loader2, ShieldAlert, TriangleAlert } from 'lucide-svelte';
	import {
		GetSshDevices, SaveSshDevice, RemoveSshDevice, ConnectSshDevice, TrustSshHost,
		DisconnectSshDevice, GetSshStatus, GetSshSteamState, EnableSshCefDebug, EventsOn
	} from '$lib/wailsjs';
	import { browser } from '$app/environment';

	const EMPTY: SshDevice = {
		id: '', name: '', host: '', port: 22, user: '', keyPath: '~/.ssh/id_ed25519', installPath: '~/Games'
	};

	let devices = $state<SshDevice[]>([]);
	let connecting = $state<string | null>(null);
	let steam = $state<SshSteamState | null>(null);
	let debuggerJustEnabled = $state(false);

	let showEditor = $state(false);
	let draft = $state<SshDevice>({ ...EMPTY });
	let portText = $state('22');

	let showTrust = $state(false);
	let trustDevice = $state<SshDevice | null>(null);
	let trustFingerprint = $state('');

	let showPassphrase = $state(false);
	let passphraseDevice = $state<SshDevice | null>(null);
	let passphrase = $state('');

	async function load() {
		if (!browser) return;
		try {
			devices = await GetSshDevices();
			sshDevice.set(await GetSshStatus());
			if ($sshDevice) await loadSteamState();
		} catch (e) {
			console.error('Failed to load SSH devices:', e);
		}
	}

	async function loadSteamState() {
		try {
			steam = await GetSshSteamState();
		} catch (e) {
			steam = null;
			toast.error('Could not read Steam state', String(e));
		}
	}

	function openEditor(device?: SshDevice) {
		draft = { ...(device ?? EMPTY) };
		portText = String(draft.port);
		showEditor = true;
	}

	async function saveDraft() {
		const port = Number(portText);
		if (!Number.isInteger(port) || port < 1 || port > 65535) {
			toast.error('Invalid port', 'Use a number between 1 and 65535.');
			return;
		}
		try {
			await SaveSshDevice({ ...draft, port, name: draft.name.trim() || draft.host.trim() });
			showEditor = false;
			devices = await GetSshDevices();
		} catch (e) {
			toast.error('Could not save device', String(e));
		}
	}

	async function remove(device: SshDevice) {
		try {
			await RemoveSshDevice(device.id);
			if ($sshDevice?.id === device.id) sshDevice.set(null);
			devices = await GetSshDevices();
		} catch (e) {
			toast.error('Could not remove device', String(e));
		}
	}

	async function handleResult(device: SshDevice, result: SshConnectResult) {
		if (result.status === 'connected') {
			sshDevice.set({ id: device.id, name: device.name, host: device.host });
			debuggerJustEnabled = false;
			toast.success('Connected', `${device.user}@${device.host}`);
			await loadSteamState();
		} else if (result.status === 'unknownHost') {
			trustDevice = device;
			trustFingerprint = result.fingerprint;
			showTrust = true;
		} else {
			toast.error(
				'Host key changed',
				`${device.host} now presents ${result.fingerprint}. Refusing to connect: it may not be your device.`
			);
		}
	}

	async function connect(device: SshDevice, pass?: string) {
		connecting = device.id;
		try {
			await handleResult(device, await ConnectSshDevice(device.id, pass));
		} catch (e) {
			const msg = String(e);
			if (msg.toLowerCase().includes('encrypted') && pass === undefined) {
				passphraseDevice = device;
				passphrase = '';
				showPassphrase = true;
			} else {
				toast.error('SSH connection failed', msg);
			}
		} finally {
			connecting = null;
		}
	}

	async function trust() {
		if (!trustDevice) return;
		const device = trustDevice;
		showTrust = false;
		connecting = device.id;
		try {
			await handleResult(device, await TrustSshHost(device.id, trustFingerprint, passphrase || undefined));
		} catch (e) {
			toast.error('SSH connection failed', String(e));
		} finally {
			connecting = null;
		}
	}

	async function submitPassphrase() {
		showPassphrase = false;
		if (passphraseDevice) await connect(passphraseDevice, passphrase);
	}

	async function disconnect() {
		await DisconnectSshDevice();
		sshDevice.set(null);
		steam = null;
	}

	async function enableDebugger() {
		try {
			await EnableSshCefDebug();
			debuggerJustEnabled = true;
			await loadSteamState();
		} catch (e) {
			toast.error('Could not enable Steam debugger', String(e));
		}
	}

	$effect(() => {
		load();
	});

	// The Hub starts a closed Steam on desktop sessions and reports when it is up.
	$effect(() => {
		if (!browser) return;
		return EventsOn('ssh:steam-changed', () => {
			if ($sshDevice) loadSteamState();
		});
	});
</script>

<div class="space-y-4">
	<div class="flex items-center justify-between">
		<h3 class="cd-section-title">SSH Devices ({devices.length})</h3>
		<Button variant="outline" size="sm" onclick={() => openEditor()}>
			<Plus class="w-4 h-4 mr-2" />
			Add SSH device
		</Button>
	</div>

	<div class="space-y-2">
		{#each devices as device (device.id)}
			{@const isConnected = $sshDevice?.id === device.id}
			<div class="cd-section p-4 space-y-3">
				<div class="flex items-center justify-between">
					<div class="flex items-center gap-3">
						<div class="relative">
							<Terminal class="w-6 h-6 cd-text-disabled" />
							{#if isConnected}
								<span class="cd-pulse absolute -bottom-0.5 -right-0.5"></span>
							{/if}
						</div>
						<div>
							<div class="font-medium flex items-center gap-2">
								<span class={isConnected ? 'cd-status-connected' : ''}>{device.name}</span>
								<span class="text-xs px-1.5 py-0.5 rounded bg-muted/50 border border-border/50">SSH</span>
							</div>
							<div class="cd-mono text-xs">{device.user}@{device.host}:{device.port}</div>
							<div class="text-xs cd-text-disabled">Installs to {device.installPath}</div>
						</div>
					</div>
					<div class="flex gap-1">
						<Button variant="ghost" size="icon" onclick={() => openEditor(device)} title="Edit">
							<Pencil class="w-4 h-4" />
						</Button>
						<Button variant="ghost" size="icon" onclick={() => remove(device)} title="Remove">
							<Trash2 class="w-4 h-4" />
						</Button>
						{#if isConnected}
							<Button variant="destructive" size="icon" onclick={disconnect} title="Disconnect">
								<LogOut class="w-4 h-4" />
							</Button>
						{:else}
							<Button size="icon" onclick={() => connect(device)} disabled={connecting === device.id} title="Connect">
								{#if connecting === device.id}
									<Loader2 class="w-4 h-4 animate-spin" />
								{:else}
									<LogIn class="w-4 h-4" />
								{/if}
							</Button>
						{/if}
					</div>
				</div>

				{#if isConnected && steam}
					{#if !steam.debuggerEnabled}
						<div class="flex items-center justify-between gap-3 text-sm">
							<span class="flex items-center gap-2 text-yellow-500">
								<TriangleAlert class="w-4 h-4" />
								Steam's debugger is off: shortcuts can't be created.
							</span>
							<Button size="sm" onclick={enableDebugger}>Enable</Button>
						</div>
					{:else if debuggerJustEnabled}
						<div class="text-sm text-yellow-500">
							Debugger enabled. Restart Steam on the device for it to take effect.
						</div>
					{/if}
					{#if !steam.steamRunning}
						<div class="flex items-center gap-2 text-sm text-yellow-500">
							<TriangleAlert class="w-4 h-4" />
							Steam is not running on the device. Open it before installing.
						</div>
					{/if}
				{/if}
			</div>
		{/each}

		{#if devices.length === 0}
			<div class="cd-section p-6 text-center text-sm cd-text-disabled">
				No SSH devices. Add one to install over SSH without the Agent or Decky.
			</div>
		{/if}
	</div>
</div>

<Dialog bind:open={showEditor} title={draft.id ? 'Edit SSH device' : 'Add SSH device'} showMascot={false}>
	<div class="space-y-3">
		<label class="block text-sm">Name<Input bind:value={draft.name} placeholder="OneXFly" /></label>
		<div class="grid grid-cols-[1fr_6rem] gap-2">
			<label class="block text-sm">Host<Input bind:value={draft.host} placeholder="192.168.0.210" /></label>
			<label class="block text-sm">Port<Input bind:value={portText} /></label>
		</div>
		<label class="block text-sm">User<Input bind:value={draft.user} placeholder="deck" /></label>
		<label class="block text-sm">Private key<Input bind:value={draft.keyPath} placeholder="~/.ssh/id_ed25519" /></label>
		<label class="block text-sm">Install path on the device<Input bind:value={draft.installPath} /></label>
		<p class="text-xs cd-text-disabled">
			Key authentication only. The key stays where it is; CapyDeploy stores its path, never its contents.
		</p>
		<div class="flex justify-end gap-2">
			<Button variant="outline" onclick={() => (showEditor = false)}>Cancel</Button>
			<Button variant="gradient" onclick={saveDraft}>Save</Button>
		</div>
	</div>
</Dialog>

<Dialog bind:open={showTrust} title="Confirm host key" showMascot={false}>
	<div class="space-y-3 text-sm">
		<div class="flex items-start gap-2">
			<ShieldAlert class="w-4 h-4 mt-0.5 shrink-0" />
			<p>First connection to {trustDevice?.host}. It presents this fingerprint:</p>
		</div>
		<div class="p-2 rounded bg-muted/50"><span class="cd-mono text-xs break-all">{trustFingerprint}</span></div>
		<p>Trust it only if it matches the one this command prints on the device:</p>
		<div class="p-2 rounded bg-muted/50">
			<span class="cd-mono text-xs break-all">ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub</span>
		</div>
		<div class="flex justify-end gap-2">
			<Button variant="outline" onclick={() => (showTrust = false)}>Cancel</Button>
			<Button variant="gradient" onclick={trust}>Trust and connect</Button>
		</div>
	</div>
</Dialog>

<Dialog bind:open={showPassphrase} title="Key passphrase" showMascot={false}>
	<div class="space-y-3 text-sm">
		<p>The key is encrypted. The passphrase is used for this connection only and is not saved.</p>
		<Input type="password" bind:value={passphrase} onkeydown={(e) => e.key === 'Enter' && submitPassphrase()} />
		<div class="flex justify-end gap-2">
			<Button variant="outline" onclick={() => (showPassphrase = false)}>Cancel</Button>
			<Button variant="gradient" onclick={submitPassphrase}>Connect</Button>
		</div>
	</div>
</Dialog>
