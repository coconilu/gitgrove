import { listen } from "@tauri-apps/api/event";
import { BookOpen, PanelLeft, PanelRight, Settings } from "lucide-react";
import { useEffect, useState } from "react";
import {
	addLocalFolder,
	CheckoutActions,
	CheckoutSwitcher,
} from "./components/CheckoutActions";
import { Dialog, Toast } from "./components/Dialog";
import FilePreview from "./components/FilePreview";
import FileTreePanel from "./components/FileTreePanel";
import IconButton from "./components/IconButton";
import LoginScreen from "./components/LoginScreen";
import MyGitHub from "./components/MyGitHub";
import ProjectDetail, { ProjectTabs } from "./components/ProjectDetail";
import TaskBoardDrawer from "./components/pm/TaskBoardDrawer";
import ResizeHandle from "./components/ResizeHandle";
import { ResourceState } from "./components/ResourceState";
import SettingsDialog from "./components/SettingsDialog";
import Sidebar from "./components/Sidebar";
import { UpdateToast } from "./components/UpdateControls";
import { activeCheckout, useStore } from "./store";
import { updates } from "./useUpdates";

export default function App() {
	const {
		auth,
		authLoaded,
		init,
		view,
		sel,
		projects,
		setCloneProgress,
		refreshCi,
		refreshStatusMap,
		layout,
		setLayout,
		compact,
		filesOverlay,
		filesView,
		hideFiles,
		showFiles,
		projectsError,
		projectsLoading,
		refreshProjects,
	} = useStore();
	const [settingsOpen, setSettingsOpen] = useState(false);
	const [localMode, setLocalMode] = useState(false);
	const filesOpen = compact ? filesOverlay : layout.filesOpen;

	// 窄窗口临时抽屉单独控制，避免缩窗时自动遮住主操作，或改写宽屏偏好。
	useEffect(() => {
		const media = window.matchMedia("(max-width: 1180px)");
		const sync = () =>
			useStore.setState({ compact: media.matches, filesOverlay: false });
		sync();
		media.addEventListener("change", sync);
		return () => media.removeEventListener("change", sync);
	}, []);

	useEffect(() => {
		init();
		const un = listen<string>("clone-progress", (e) =>
			setCloneProgress(e.payload),
		);
		return () => {
			un.then((f) => f());
		};
	}, [init, setCloneProgress]);

	useEffect(() => {
		void updates.loadVersion();
		void updates.checkForUpdates();
		const timer = setInterval(
			() => void updates.checkForUpdates(),
			30 * 60 * 1000,
		);
		return () => clearInterval(timer);
	}, []);

	const hit = activeCheckout(projects, sel);
	const checkout = hit?.c;
	const repo = hit?.p;
	// 分支运行一次覆盖整个项目，切换同项目的工作树只重读本地改动。
	useEffect(() => {
		if (checkout) void refreshStatusMap(checkout);
	}, [checkout, refreshStatusMap]);
	useEffect(() => {
		if (repo && auth?.loggedIn) void refreshCi(repo);
	}, [repo, auth, refreshCi]);

	if (!authLoaded && !projects.length)
		return (
			<div className="app">
				<div className="login-wrap" style={{ color: "var(--muted)" }}>
					加载中…
				</div>
			</div>
		);

	if (!auth?.loggedIn && !localMode && projects.length === 0)
		return (
			<div className="app">
				<LoginScreen
					onSkip={() => {
						setLocalMode(true);
						useStore.getState().setView("projects");
					}}
				/>
				<div className="login-settings">
					<IconButton
						label="打开设置"
						icon={Settings}
						onClick={() => setSettingsOpen(true)}
					/>
					<TaskBoardDrawer />
				</div>
				<Dialog />
				{settingsOpen && (
					<SettingsDialog onClose={() => setSettingsOpen(false)} />
				)}
				<Toast />
				<UpdateToast />
			</div>
		);

	const project =
		repo ??
		(sel?.kind === "project"
			? projects.find((p) => p.id === sel.pid)
			: undefined) ??
		projects[0];
	return (
		<div
			className="app"
			style={
				{
					"--sidebar-width": layout.sidebarWidth + "px",
					"--files-width": layout.filesWidth + "px",
				} as React.CSSProperties
			}
		>
			{layout.sidebarOpen && (
				<>
					<Sidebar onSettings={() => setSettingsOpen(true)} />
					<ResizeHandle
						label="项目面板宽度"
						min={200}
						max={340}
						value={layout.sidebarWidth}
						onChange={(sidebarWidth) => setLayout({ sidebarWidth })}
					/>
				</>
			)}
			{layout.sidebarOpen && (
				<button
					className="sidebar-scrim"
					aria-label="关闭浮动项目面板"
					onClick={() => setLayout({ sidebarOpen: false })}
				/>
			)}
			<div className="workbench">
				<header className="workspace-header">
					{!layout.sidebarOpen && (
						<IconButton
							icon={PanelLeft}
							label="显示项目面板"
							aria-expanded={layout.sidebarOpen}
							aria-controls="project-sidebar"
							onClick={() => setLayout({ sidebarOpen: !layout.sidebarOpen })}
						/>
					)}
					<div className="workspace-identity">
						<BookOpen size={19} aria-hidden />
						<strong title={project?.localPath}>
							{view === "github"
								? "GitHub 仓库"
								: project?.providerIdentity
									? project.providerIdentity.owner +
										" / " +
										project.providerIdentity.repo
									: (project?.name ?? "本地项目")}
						</strong>
						{view === "projects" && hit && (
							<CheckoutSwitcher p={hit.p} c={hit.c} />
						)}
					</div>
					{view === "projects" && hit && (
						<CheckoutActions p={hit.p} c={hit.c} />
					)}
					{view === "projects" && !filesOpen && (
						<IconButton
							icon={PanelRight}
							label="显示文件面板"
							disabled={!hit}
							aria-expanded={filesOpen}
							aria-controls="file-panel"
							onClick={() => showFiles(filesView)}
						/>
					)}
					{!layout.sidebarOpen && (
						<IconButton
							label="打开设置"
							icon={Settings}
							onClick={() => setSettingsOpen(true)}
						/>
					)}
					<TaskBoardDrawer />
				</header>
				<div className="workspace-body">
					<main className="main">
						{view === "github" ? (
							<MyGitHub />
						) : project ? (
							<>
								<ProjectTabs />
								{sel?.kind === "file" ? (
									<FilePreview fkey={sel.key} co={sel.co} />
								) : (
									<ProjectDetail key={project.id} p={project} />
								)}
							</>
						) : (
							<div className="content">
								<ResourceState
									loading={projectsLoading}
									error={projectsError}
									onRetry={() => refreshProjects()}
									title="还没有项目"
									detail="添加已有 Git 仓库，或从 GitHub 克隆一个仓库。"
									action={
										<button className="btn primary" onClick={addLocalFolder}>
											添加本地项目
										</button>
									}
								/>
							</div>
						)}
					</main>
					{view === "projects" && hit && filesOpen && (
						<>
							<ResizeHandle
								label="文件面板宽度"
								min={240}
								max={420}
								value={layout.filesWidth}
								reverse
								onChange={(filesWidth) => setLayout({ filesWidth })}
							/>
							<button
								className="files-scrim"
								aria-label="关闭浮动文件面板"
								onClick={hideFiles}
							/>
							<FileTreePanel key={hit.c.id} />
						</>
					)}
				</div>
			</div>
			<Toast />
			<Dialog />
			{settingsOpen && (
				<SettingsDialog onClose={() => setSettingsOpen(false)} />
			)}
			<UpdateToast />
		</div>
	);
}
