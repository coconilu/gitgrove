import { openUrl } from "@tauri-apps/plugin-opener";
import { ChevronDown } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { create } from "zustand";
import * as api from "../api";
import { useStore } from "../store";

type Destination =
	| api.AgentDestination
	| "zcode"
	| "editor"
	| "terminal"
	| "explorer"
	| "github";
const labels: Record<Destination, string> = {
	antigravity: "Antigravity",
	agy: "Antigravity CLI",
	codex: "Codex",
	kimi: "Kimi Code",
	kimidesktop: "Kimi Code Desktop",
	dsh: "DSH",
	zcode: "ZCode",
	editor: "默认编辑器",
	terminal: "默认终端",
	explorer: "文件资源管理器",
	github: "GitHub",
};
// Shared across the header and repository list, including component remounts.
const useOpening = create<{ target: Destination | null }>(() => ({
	target: null,
}));
let supportRequest: Promise<api.AgentOpenSupport> | undefined;
function supportsAgents() {
	supportRequest ??= api.agentOpenSupport().catch((error) => {
		supportRequest = undefined;
		throw error;
	});
	return supportRequest;
}

type InstalledTools = {
	antigravity: boolean;
	agy: boolean;
	kimiDesktop: boolean;
};
async function detectInstalledTools(): Promise<InstalledTools> {
	const [antigravity, agy, kimiDesktop] = await Promise.all([
		api.antigravityInstalled(),
		api.agyInstalled(),
		api.kimiDesktopInstalled(),
	]);
	return { antigravity, agy, kimiDesktop };
}

export function OpenInMenu({
	path,
	githubUrl,
	quickEditor = false,
}: {
	path: string;
	githubUrl?: string;
	quickEditor?: boolean;
}) {
	const target = useOpening((s) => s.target);
	const [open, setOpen] = useState(false);
	const [supported, setSupported] = useState<api.AgentOpenSupport | null>(null);
	const [installed, setInstalled] = useState<InstalledTools | null>(null);
	const [error, setError] = useState("");
	const container = useRef<HTMLDivElement>(null);
	const trigger = useRef<HTMLButtonElement>(null);
	const unsupported = supported
		? (Object.keys(supported) as api.AgentDestination[]).filter(
				(agent) => !supported[agent],
			)
		: [];
	useEffect(() => {
		if (!open) return;
		setError("");
		let cancelled = false;
		// 每次展开重新检查安装状态，安装/移动应用后无需重启 GitGrove。
		setInstalled(null);
		void Promise.all([supportsAgents(), detectInstalledTools()]).then(
			([agents, tools]) => {
				if (cancelled) return;
				setSupported(agents);
				setInstalled(tools);
			},
			() => !cancelled && setError("无法检查工具支持，请关闭菜单后重试。"),
		);
		const closeOutside = (event: PointerEvent) => {
			if (!container.current?.contains(event.target as Node)) setOpen(false);
		};
		document.addEventListener("pointerdown", closeOutside);
		return () => {
			cancelled = true;
			document.removeEventListener("pointerdown", closeOutside);
		};
	}, [open]);
	const launch = async (destination: Destination) => {
		if (useOpening.getState().target !== null) return;
		useOpening.setState({ target: destination });
		setError("");
		try {
			if (destination === "editor") await api.openInEditor(path);
			else if (destination === "terminal") await api.openInTerminal(path);
			else if (destination === "explorer") await api.revealInExplorer(path);
			else if (destination === "zcode") await api.openInZcode(path);
			else if (destination === "github") {
				if (githubUrl) await openUrl(githubUrl);
			} else {
				const result = await api.openInAgent(path, destination);
				useStore.getState().toast(result.message);
			}
			setOpen(false);
			trigger.current?.focus();
		} catch (error) {
			setError(String(error));
			// Navigation may have unmounted the originating menu during startup.
			useStore.getState().toast(String(error));
			// Disabling the clicked option can drop focus to body. Restore this
			// menu's keyboard path without taking focus from another control/modal.
			if (
				document.activeElement === document.body &&
				!document.querySelector("dialog[open]") &&
				trigger.current?.getAttribute("aria-expanded") === "true"
			) {
				trigger.current.focus();
			}
		} finally {
			useOpening.setState({ target: null });
		}
	};
	return (
		<div
			className="more-menu open-in-menu"
			ref={container}
			onKeyDown={(event) => {
				if (event.key === "Escape") {
					setOpen(false);
					trigger.current?.focus();
				}
			}}
		>
			{quickEditor && (
				<button
					className="btn primary quick-editor"
					disabled={target !== null}
					title={path}
					onClick={() => void launch("editor")}
				>
					{target ? `正在打开 ${labels[target]}…` : "在编辑器中打开"}
				</button>
			)}
			<button
				className={
					"btn primary open-in-trigger" + (quickEditor ? " quick-menu" : "")
				}
				ref={trigger}
				aria-expanded={open}
				aria-label={quickEditor ? "选择其他打开方式" : undefined}
				title={quickEditor ? "选择其他打开方式" : path}
				onClick={() => setOpen(!open)}
			>
				{quickEditor
					? null
					: target
						? `正在打开 ${labels[target]}…`
						: "在…中打开"}
				<ChevronDown size={16} aria-hidden="true" focusable="false" />
			</button>
			{open && (
				<div
					className="more-popover open-in-popover"
					aria-busy={target !== null}
				>
					{(Object.keys(labels) as Destination[])
						.filter((destination) => destination !== "github" || githubUrl)
						.map((destination) => {
							const isAgent =
								destination === "antigravity" ||
								destination === "agy" ||
								destination === "codex" ||
								destination === "kimi" ||
								destination === "kimidesktop" ||
								destination === "dsh";
							const missing =
								isAgent &&
								supported?.[destination] === true &&
								installed !== null &&
								((destination === "antigravity" && !installed.antigravity) ||
									(destination === "agy" && !installed.agy) ||
									(destination === "kimidesktop" && !installed.kimiDesktop));
							return (
								<button
									key={destination}
									disabled={
										target !== null ||
										(isAgent && supported?.[destination] !== true) ||
										missing ||
										((destination === "antigravity" ||
											destination === "agy" ||
											destination === "kimidesktop") &&
											installed === null)
									}
									title={
										missing
											? `未检测到 ${labels[destination]}，安装后重新打开此菜单即可使用`
											: undefined
									}
									onClick={() => void launch(destination)}
								>
									在 {labels[destination]} 中打开
								</button>
							);
						})}
					{unsupported.length > 0 && (
						<p className="muted">
							当前平台暂不支持：
							{unsupported.map((agent) => labels[agent]).join(" / ")}。
						</p>
					)}
					{supported?.kimidesktop && installed?.kimiDesktop === false && (
						<p className="muted">
							未检测到 Kimi Code Desktop，安装后重新打开此菜单即可使用。
						</p>
					)}
					{supported === null && !error && (
						<p className="muted">检查工具支持…</p>
					)}
					{error && (
						<p className="inline-error" role="alert">
							{error}
						</p>
					)}
				</div>
			)}
		</div>
	);
}
