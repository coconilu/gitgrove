import { createStore } from "zustand/vanilla";

export const DISMISSED_UPDATES_KEY = "gitgrove.updates.dismissed.v1";
export type UpdateEvent =
	| {
			event: "Progress";
			downloaded: number;
			total: number | null;
			resumed: boolean;
	  }
	| {
			event: "Retrying";
			retry: number;
			maxRetries: number;
			delaySecs: number;
			reason: string;
	  }
	| { event: "Verifying" }
	| { event: "Installing" };
type UpdateHandle = {
	version: string;
	downloadAndInstall: (notify: (event: UpdateEvent) => void) => Promise<void>;
	close: () => Promise<void>;
};
type Dependencies = {
	getVersion: () => Promise<string>;
	check: () => Promise<UpdateHandle | null>;
	readDismissed: () => string | null;
	writeDismissed: (value: string) => void;
};
export type InstallStatus =
	| "idle"
	| "downloading"
	| "retrying"
	| "verifying"
	| "installing"
	| "installed"
	| "error";
export interface UpdateState {
	currentVersion: string | null;
	versionLoading: boolean;
	versionError: boolean;
	availableVersion: string | null;
	dismissedVersions: string[];
	checkStatus: "idle" | "checking" | "checked" | "error";
	checkError: string;
	installStatus: InstallStatus;
	installError: string;
	retry: Extract<UpdateEvent, { event: "Retrying" }> | null;
	resumed: boolean;
	downloaded: number;
	total: number | null;
}

export function installLocked(status: InstallStatus) {
	return (
		status === "downloading" ||
		status === "retrying" ||
		status === "verifying" ||
		status === "installing" ||
		status === "installed"
	);
}

// 网络错误可能携带 GitHub 临时下载地址，不将签名参数显示到界面。
function errorText(error: unknown): string {
	const message = error instanceof Error ? error.message : String(error ?? "");
	return (
		message
			.replace(/https?:\/\/[^\s)]+/gi, (url) => {
				try {
					return new URL(url).hostname;
				} catch {
					return "更新服务器";
				}
			})
			.trim()
			.slice(0, 300) || "未收到具体错误信息，请重试。"
	);
}

const resetTransfer = {
	installError: "",
	retry: null,
	resumed: false,
	downloaded: 0,
	total: null,
};

// The updater handle belongs to the app, never to a toast or an open dialog.
export function createUpdateController(deps: Dependencies) {
	let candidate: UpdateHandle | null = null;
	let dismissedVersions: string[] = [];
	try {
		const saved: unknown = JSON.parse(deps.readDismissed() ?? "[]");
		if (Array.isArray(saved))
			dismissedVersions = saved.filter(
				(v): v is string => typeof v === "string",
			);
	} catch {
		// Storage may be unavailable; dismissal still works for this session.
	}
	const store = createStore<UpdateState>(() => ({
		currentVersion: null,
		versionLoading: false,
		versionError: false,
		availableVersion: null,
		dismissedVersions,
		checkStatus: "idle",
		checkError: "",
		installStatus: "idle",
		...resetTransfer,
	}));
	const release = async (handle: UpdateHandle | null) => {
		try {
			await handle?.close();
		} catch {
			// A failed cleanup must not discard the newly checked update.
		}
	};

	const loadVersion = async () => {
		if (store.getState().versionLoading || store.getState().currentVersion)
			return;
		store.setState({ versionLoading: true, versionError: false });
		try {
			store.setState({ currentVersion: await deps.getVersion() });
		} catch {
			store.setState({ versionError: true });
		} finally {
			store.setState({ versionLoading: false });
		}
	};

	const checkForUpdates = async () => {
		const state = store.getState();
		if (state.checkStatus === "checking" || installLocked(state.installStatus))
			return;
		store.setState({ checkStatus: "checking", checkError: "" });
		try {
			const next = await deps.check();
			const previous = candidate;
			candidate = next;
			const keepError =
				state.installStatus === "error" &&
				next?.version === state.availableVersion;
			store.setState({
				availableVersion: next?.version ?? null,
				checkStatus: "checked",
				...(keepError
					? {}
					: { ...resetTransfer, installStatus: "idle" as const }),
			});
			if (previous !== next) await release(previous);
		} catch (error) {
			// Keep an already discovered update usable when a later check fails.
			store.setState({ checkStatus: "error", checkError: errorText(error) });
		}
	};

	const dismiss = () => {
		const { availableVersion, dismissedVersions } = store.getState();
		if (!availableVersion || dismissedVersions.includes(availableVersion))
			return;
		const next = [...dismissedVersions, availableVersion];
		store.setState({ dismissedVersions: next });
		try {
			deps.writeDismissed(JSON.stringify(next));
		} catch {
			// Retain the in-memory dismissal even if persistence is unavailable.
		}
	};

	const install = async () => {
		const state = store.getState();
		if (
			!candidate ||
			state.checkStatus === "checking" ||
			installLocked(state.installStatus)
		)
			return;
		const selected = candidate;
		// Set the shared lock synchronously, before the first asynchronous operation.
		store.setState({
			installStatus: "downloading",
			...resetTransfer,
		});
		let active = true;
		try {
			await selected.downloadAndInstall((event) => {
				if (!active) return;
				switch (event.event) {
					case "Progress":
						store.setState({
							installStatus: "downloading",
							downloaded: event.downloaded,
							total: event.total,
							resumed: event.resumed,
							retry: null,
						});
						break;
					case "Retrying":
						store.setState({ installStatus: "retrying", retry: event });
						break;
					case "Verifying":
						store.setState({ installStatus: "verifying", retry: null });
						break;
					case "Installing":
						store.setState({ installStatus: "installing", retry: null });
						break;
				}
			});
			// Windows exits into the installer. Other platforms need a manual restart.
			store.setState({ installStatus: "installed" });
		} catch (error) {
			store.setState({
				installStatus: "error",
				retry: null,
				installError: errorText(error),
			});
		} finally {
			active = false;
		}
	};

	return { store, loadVersion, checkForUpdates, dismiss, install };
}
