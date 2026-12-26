export interface VersionInfo {
	version: string;
	commit: string;
	buildDate: string;
}

export interface IssueReport {
	/** What the form's "Environment" field will say. */
	environment: string;
	/** Bug form with that text filled in; opened in the browser. */
	url: string;
	/** How to report a vulnerability in private. */
	securityUrl: string;
}

export interface AgentStatus {
	running: boolean;
	name: string;
	platform: string;
	version: string;
	port: number;
	ips: string[];
	acceptConnections: boolean;
	connectedHub?: ConnectedHub | null;
	telemetryEnabled: boolean;
	telemetryInterval: number;
	consoleLogEnabled: boolean;
}

export interface ConnectedHub {
	name: string;
	ip: string;
}

export interface SteamUserInfo {
	id: string;
	name: string;
}

export interface ShortcutInfo {
	appId: number;
	name: string;
	exe: string;
	startDir: string;
}


// ---------------------------------------------------------------------------
// Self-update
// ---------------------------------------------------------------------------

export interface UpdateInfo {
	currentVersion: string;
	latestVersion: string;
	releaseUrl: string;
	notes: string;
	assetName: string;
	downloadUrl: string;
	size: number;
	sha256: string | null;
	checksumsUrl: string | null;
}

export interface UpdateStatus {
	currentVersion: string;
	supported: boolean;
	installMethod: string | null;
	unsupportedReason: string | null;
	update: UpdateInfo | null;
}

export interface UpdateProgress {
	downloaded: number;
	total: number | null;
}
