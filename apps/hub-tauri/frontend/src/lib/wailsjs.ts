// Tauri adapter — replaces Wails bindings with Tauri invoke/listen.
// This is the ONLY file that changed from the original Svelte frontend.

import { invoke } from '@tauri-apps/api/core';
import type { UpdateStatus } from '$lib/types';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
	DiscoveredAgent, ConnectionStatus, VersionInfo, HubInfo,
	GameSetup, InstalledGame, SearchResult, ImageData, ArtworkFileResult,
	FsListResponse, SshDevice, SshConnectResult, SshStatus, SshSteamState
} from '$lib/types';

// ---------------------------------------------------------------------------
// Runtime events (Wails-compatible wrapper)
// ---------------------------------------------------------------------------

export function EventsOn(name: string, cb: (...data: any[]) => void): () => void {
	let unlisten: UnlistenFn | null = null;
	listen(name, (event) => cb(event.payload)).then((fn) => {
		unlisten = fn;
	});
	return () => {
		if (unlisten) unlisten();
	};
}

export function EventsOff(_name: string): void {
	// No-op — Tauri uses the unlisten function returned by EventsOn.
}

// ---------------------------------------------------------------------------
// Connection commands
// ---------------------------------------------------------------------------

export const GetDiscoveredAgents = () => invoke<DiscoveredAgent[]>('get_discovered_agents');
export const RefreshDiscovery = () => invoke<DiscoveredAgent[]>('refresh_discovery');
export const ConnectAgent = (agentID: string) => invoke<string>('connect_agent', { agentId: agentID });
export const DisconnectAgent = () => invoke<void>('disconnect_agent');
export const GetConnectionStatus = () => invoke<ConnectionStatus>('get_connection_status');
export const GetAgentInstallPath = () => invoke<string>('get_agent_install_path');

// ---------------------------------------------------------------------------
// SSH devices
// ---------------------------------------------------------------------------

export const GetSshDevices = () => invoke<SshDevice[]>('get_ssh_devices');
export const SaveSshDevice = (device: SshDevice) => invoke<SshDevice>('save_ssh_device', { device });
export const RemoveSshDevice = (id: string) => invoke<void>('remove_ssh_device', { id });
export const ConnectSshDevice = (id: string, passphrase?: string) =>
	invoke<SshConnectResult>('connect_ssh_device', { id, passphrase: passphrase ?? null });
export const TrustSshHost = (id: string, fingerprint: string, passphrase?: string) =>
	invoke<SshConnectResult>('trust_ssh_host', { id, fingerprint, passphrase: passphrase ?? null });
export const DisconnectSshDevice = () => invoke<void>('disconnect_ssh_device');
export const GetSshStatus = () => invoke<SshStatus | null>('get_ssh_status');
export const GetSshSteamState = () => invoke<SshSteamState>('get_ssh_steam_state');
export const EnableSshCefDebug = () => invoke<void>('enable_ssh_cef_debug');

// ---------------------------------------------------------------------------
// Console log commands
// ---------------------------------------------------------------------------

export const SetConsoleLogFilter = (levelMask: number) =>
	invoke<void>('set_console_log_filter', { levelMask });
export const SetConsoleLogEnabled = (enabled: boolean) =>
	invoke<void>('set_console_log_enabled', { enabled });

// ---------------------------------------------------------------------------
// Game log wrapper
// ---------------------------------------------------------------------------

export const SetGameLogWrapper = (appID: number, enabled: boolean) =>
	invoke<void>('set_game_log_wrapper', { appId: appID, enabled });

// ---------------------------------------------------------------------------
// Game log directory
// ---------------------------------------------------------------------------

export const GetGameLogDirectory = () => invoke<string>('get_game_log_directory');
export const SetGameLogDirectory = (path: string) =>
	invoke<void>('set_game_log_directory', { path });

// ---------------------------------------------------------------------------
// Pairing commands
// ---------------------------------------------------------------------------

export const ConfirmPairing = (pin: string) =>
	invoke<void>('confirm_pairing', { agentId: (window as any).__pairingAgentId || '', code: pin });
export const CancelPairing = () => invoke<void>('cancel_pairing');

// ---------------------------------------------------------------------------
// Game setup commands
// ---------------------------------------------------------------------------

export const GetGameSetups = () => invoke<GameSetup[]>('get_game_setups');
export const AddGameSetup = (setup: any) => invoke<void>('add_game_setup', { setup });
export const UpdateGameSetup = (id: string, setup: any) =>
	invoke<void>('update_game_setup', { id, setup });
export const RemoveGameSetup = (id: string) => invoke<void>('remove_game_setup', { id });
export const SelectFolder = () => invoke<string>('select_folder');
export const UploadGame = (id: string) => invoke<void>('upload_game', { id });
export const CancelUpload = () => invoke<void>('cancel_upload');

// ---------------------------------------------------------------------------
// Installed games commands
// ---------------------------------------------------------------------------

export const GetInstalledGames = (agentID: string) =>
	invoke<InstalledGame[]>('get_installed_games', { agentId: agentID });
export const DeleteGame = (agentID: string, appID: number) =>
	invoke<void>('delete_game', { agentId: agentID, appId: appID });
export const UpdateGameArtwork = (
	appID: number,
	grid: string,
	hero: string,
	logo: string,
	icon: string,
	gameID: number
) => invoke<void>('update_game_artwork', { appId: appID, grid, hero, logo, icon, gameId: gameID });

// ---------------------------------------------------------------------------
// Version / Hub info
// ---------------------------------------------------------------------------

export const GetVersion = () => invoke<VersionInfo>('get_version');
export const GetHubInfo = () => invoke<HubInfo>('get_hub_info');
export const GetHubName = () => invoke<string>('get_hub_name');
export const SetHubName = (name: string) => invoke<void>('set_hub_name', { name });

// ---------------------------------------------------------------------------
// Settings / Cache
// ---------------------------------------------------------------------------

export const GetSteamGridDBAPIKey = () => invoke<string>('get_steamgriddb_api_key');
export const SetSteamGridDBAPIKey = (key: string) =>
	invoke<void>('set_steamgriddb_api_key', { key });
export const GetCacheSize = () => invoke<number>('get_cache_size');
export const ClearImageCache = () => invoke<void>('clear_image_cache');
export const OpenCacheFolder = () => invoke<void>('open_cache_folder');
export const GetImageCacheEnabled = () => invoke<boolean>('get_image_cache_enabled');
export const SetImageCacheEnabled = (enabled: boolean) =>
	invoke<void>('set_image_cache_enabled', { enabled });

// ---------------------------------------------------------------------------
// Filesystem browser
// ---------------------------------------------------------------------------

export const FsList = (path: string, showHidden: boolean) =>
	invoke<FsListResponse>('fs_list', { path, showHidden });
export const FsMkdir = (path: string) => invoke<void>('fs_mkdir', { path });
export const FsDelete = (path: string) => invoke<void>('fs_delete', { path });
export const FsRename = (oldPath: string, newPath: string) =>
	invoke<void>('fs_rename', { oldPath, newPath });
export const FsDownload = (path: string) => invoke<void>('fs_download', { path });
export const FsDownloadPath = (path: string, isDir: boolean) =>
	invoke<number>('fs_download_path', { path, isDir });
export const FsDownloadBatch = (paths: [string, boolean][]) =>
	invoke<number>('fs_download_batch', { paths });
export const FsUpload = (destinationDir: string) =>
	invoke<void>('fs_upload', { destinationDir });
export const FsUploadLocal = (paths: string[], destinationDir: string) =>
	invoke<number>('fs_upload_local', { paths, destinationDir });
export const FsCancelTransfer = () => invoke<void>('fs_cancel_transfer');

// ---------------------------------------------------------------------------
// Artwork file selection
// ---------------------------------------------------------------------------

export const SelectArtworkFile = () => invoke<ArtworkFileResult>('select_artwork_file');
export const GetArtworkPreview = (url: string) => invoke<string>('get_artwork_preview', { url });

// ---------------------------------------------------------------------------
// SteamGridDB commands
// ---------------------------------------------------------------------------

export const SearchGames = (query: string) => invoke<SearchResult[]>('search_games', { query });
export const GetGrids = (gameID: number, filters: any, page: number) =>
	invoke<ImageData[]>('get_grids', { gameId: gameID, filters, page });
export const GetHeroes = (gameID: number, filters: any, page: number) =>
	invoke<ImageData[]>('get_heroes', { gameId: gameID, filters, page });
export const GetLogos = (gameID: number, filters: any, page: number) =>
	invoke<ImageData[]>('get_logos', { gameId: gameID, filters, page });
export const GetIcons = (gameID: number, filters: any, page: number) =>
	invoke<ImageData[]>('get_icons', { gameId: gameID, filters, page });

// ---------------------------------------------------------------------------
// Self-update
// ---------------------------------------------------------------------------

export const CheckForUpdate = () => invoke<UpdateStatus>('check_for_update');
export const InstallUpdate = () => invoke<void>('install_update');
