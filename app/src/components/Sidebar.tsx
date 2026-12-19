import {
	ChevronRight,
	CircleCheck,
	Download,
	Ellipsis,
	FolderPlus,
	GitBranch,
	ListFilter,
	LockKeyhole,
	PanelLeftClose,
	Plus,
	RefreshCw,
	Search,
	Settings,
} from "lucide-react";
import { useState } from "react";
import appIcon from "../../src-tauri/icons/64x64.png";
import * as api from "../api";
import { activeCheckout, selectionProject } from "../navigation";
import { useStore } from "../store";
import type { CheckoutInfo, Project } from "../types";
import { branchRun } from "../worktree";
import {
	addLocalFolder,
	LinkBadge,
	newWorktree,
	RunIcon,
} from "./CheckoutActions";
import IconButton from "./IconButton";
import { ResourceState } from "./ResourceState";
import { Button } from "./ui/button";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuTrigger,
} from "./ui/dropdown-menu";
import { Input } from "./ui/input";

// 私有项目在名称右侧显示的 tag；与 MyGitHub 仓库列表一样复用 .priv 样式。
// 返回纯数据而非 JSX：node 测试无法整体加载含 JSX 的本文件，只能提取此函数求值
export const privateTag = (p: Pick<Project, "isPrivate">) =>
	p.isPrivate ? { className: "priv", label: "私有" } : null;

export default function Sidebar({ onSettings }: { onSettings: () => void }) {
	const s = useStore();
	const [query, setQuery] = useState("");
	const active = selectionProject(s.projects, s.sel);
	const q = query.trim().toLowerCase();
	// 搜索时强制展开命中的分组显示匹配子项；清空搜索后回落到用户自己的展开状态
	const isExpanded = (pid: string) => q !== "" || (s.expanded[pid] ?? false);
	const allExpanded =
		s.projects.length > 0 && s.projects.every((p) => s.expanded[p.id]);
	const projects = s.projects.filter(
		(p) =>
			!q ||
			(
				p.name +
				" " +
				p.localPath +
				" " +
				p.checkouts.map((c) => c.branch).join(" ")
			)
				.toLowerCase()
				.includes(q),
	);
	const selectCheckout = (c: CheckoutInfo) => {
		s.setSel({ kind: "checkout", cid: c.id });
		s.setView("projects");
	};
	const remove = (p: Project) =>
		s.openDialog({
			kind: "confirm",
			title: "移除项目 " + p.name + "？",
			message:
				p.localPath + "\n仅从 GitGrove 列表移除，保留所有本地文件和工作树。",
			okText: "仅移除，保留文件",
			secondaryText: "检查回收范围…",
			onSubmit: async () => {
				await api.removeProject(p.id);
				await s.refreshProjects();
				s.toast("项目已移除，本地文件保留");
			},
			onSecondary: async () => {
				const preview = await api.projectRemovalPreview(p.id);
				s.openDialog({
					kind: "confirm",
					title: "将整个主工作区移入回收站？",
					message: [
						preview.path,
						"将移除此目录及其中的所有文件（含 .git 和忽略文件）。不会移除其他目录。",
						preview.localCommits
							? `有 ${preview.localCommits} 个提交未在本地记录的远端分支中找到。`
							: "",
						preview.ignoredEntries
							? `包含 ${preview.ignoredEntries} 项 Git 忽略的文件或目录。`
							: "",
					]
						.filter(Boolean)
						.join("\n"),
					danger: true,
					okText: "移入回收站",
					onSubmit: async () => {
						await api.removeProject(p.id, preview);
						await s.refreshProjects();
						s.toast("项目已移除，主工作区已入回收站");
					},
				});
			},
		});
	const current = activeCheckout(s.projects, s.sel)?.c;
	const checkout = (p: Project, c: CheckoutInfo, showProject = false) => {
		const selected = s.view === "projects" && current?.id === c.id;
		const status =
			s.auth?.loggedIn && p.providerIdentity
				? branchRun(s.ci, c)?.status
				: undefined;
		return (
			<div
				className={"checkout-row" + (selected ? " selected" : "")}
				key={c.id}
			>
				<button
					className="checkout-select"
					title={c.path}
					aria-current={selected ? "true" : undefined}
					onClick={() => selectCheckout(c)}
				>
					<GitBranch size={16} aria-hidden />
					<span className="checkout-name">
						{showProject && <span className="muted">{p.name} / </span>}
						{c.branch}
						{c.isPrimary && <span className="checkout-meta">主工作区</span>}
					</span>
					{c.isLocked ? (
						<LockKeyhole size={15} aria-label="已锁定" />
					) : (
						status && status !== "none" && <RunIcon status={status} />
					)}
				</button>
				{c.linkedWorkItem && <LinkBadge p={p} c={c} link={c.linkedWorkItem} />}
			</div>
		);
	};
	const lanes: Record<string, { p: Project; c: CheckoutInfo }[]> = {};
	for (const p of projects)
		for (const c of p.checkouts) {
			const label =
				c.linkedWorkItem?.type === "pr"
					? "关联 PR"
					: c.linkedWorkItem
						? "关联 Issue"
						: "未关联任务";
			(lanes[label] ??= []).push({ p, c });
		}
	return (
		<aside id="project-sidebar" className="sidebar" aria-label="项目导航">
			<div className="sidebar-heading">
				<img src={appIcon} width={32} height={32} alt="" />
				<strong>GitGrove</strong>
				<IconButton
					label="收起项目面板"
					icon={PanelLeftClose}
					onClick={() => s.setLayout({ sidebarOpen: false })}
				/>
			</div>
			<nav className="side-nav" aria-label="全局导航">
				<button
					className={"nav-chip" + (s.view === "projects" ? " on" : "")}
					aria-current={s.view === "projects" ? "page" : undefined}
					onClick={() => s.setView("projects")}
				>
					本地项目
				</button>
				<button
					className={"nav-chip" + (s.view === "github" ? " on" : "")}
					aria-current={s.view === "github" ? "page" : undefined}
					onClick={() => s.setView("github")}
				>
					GitHub 仓库
				</button>
			</nav>
			<div className="sidebar-search panel-search">
				<Search size={16} aria-hidden />
				<Input
					type="search"
					id="sidebar-project-search"
					aria-label="搜索本地项目或分支"
					placeholder="搜索项目或分支"
					value={query}
					onChange={(e) => setQuery(e.target.value)}
				/>
			</div>
			<div className="group-by">
				<span>{s.groupBy === "repo" ? "工作区" : "任务关联"}</span>
				<div className="group-by-ops">
					<DropdownMenu>
						<DropdownMenuTrigger
							className="icon-button"
							aria-label="分组和展开方式"
						>
							<ListFilter size={17} aria-hidden />
						</DropdownMenuTrigger>
						<DropdownMenuContent>
							{(["repo", "status"] as const).map((group) => (
								<DropdownMenuItem
									key={group}
									onSelect={() => s.setGroupBy(group)}
								>
									{s.groupBy === group && <CircleCheck size={14} aria-hidden />}
									{group === "repo" ? "按项目" : "按任务关联"}
								</DropdownMenuItem>
							))}
							{s.groupBy === "repo" && (
								<DropdownMenuItem
									disabled={!!q}
									onSelect={() => s.setAllExpanded(!allExpanded)}
								>
									{allExpanded ? "全部收起" : "全部展开"}
								</DropdownMenuItem>
							)}
						</DropdownMenuContent>
					</DropdownMenu>
					<IconButton
						label="刷新项目"
						icon={RefreshCw}
						busy={s.projectsLoading}
						onClick={() => s.refreshProjects()}
					/>
					<IconButton
						label={active ? "新建工作树" : "添加本地项目"}
						icon={Plus}
						onClick={() => (active ? newWorktree(active) : addLocalFolder())}
					/>
				</div>
			</div>
			<div className="rows">
				{s.projectsError && (
					<ResourceState
						error={s.projectsError}
						onRetry={() => s.refreshProjects()}
					/>
				)}
				{s.projectsLoading && !s.projects.length && <ResourceState loading />}
				{!s.projectsLoading && !s.projectsError && !projects.length && (
					<ResourceState
						title={q ? "没有匹配的项目" : "还没有本地项目"}
						detail={
							q
								? "换个名称或分支名试试。"
								: "添加已有目录，或从 GitHub 克隆仓库。"
						}
					/>
				)}
				{s.groupBy === "repo"
					? projects.map((p) => {
							const tag = privateTag(p);
							return (
								<div className="proj" key={p.id}>
									<div
										className={
											"project-row" +
											(active?.id === p.id && s.view === "projects"
												? " current"
												: "")
										}
									>
										<button
											className="project-toggle"
											aria-label={
												(isExpanded(p.id) ? "收起 " : "展开 ") + p.name
											}
											aria-expanded={isExpanded(p.id)}
											disabled={!!q}
											onClick={() => s.toggleProject(p.id)}
										>
											<ChevronRight
												className="project-chevron"
												size={16}
												aria-hidden
											/>
										</button>
										<button
											className="project-select"
											title={p.localPath}
											onClick={() => {
												if (!q && !isExpanded(p.id)) s.toggleProject(p.id);
												s.openProject(p.id);
											}}
										>
											<span className="dot" style={{ background: p.color }} />
											<span className="project-name">{p.name}</span>
											{tag && (
												<span className={tag.className}>{tag.label}</span>
											)}
											<span className="count-pill">{p.checkouts.length}</span>
										</button>
										<DropdownMenu>
											<DropdownMenuTrigger
												className="project-menu-trigger"
												aria-label={"项目操作：" + p.name}
											>
												<Ellipsis size={15} aria-hidden />
											</DropdownMenuTrigger>
											<DropdownMenuContent>
												<DropdownMenuItem onSelect={() => remove(p)}>
													移除项目…
												</DropdownMenuItem>
											</DropdownMenuContent>
										</DropdownMenu>
									</div>
									{isExpanded(p.id) && p.checkouts.map((c) => checkout(p, c))}
								</div>
							);
						})
					: Object.entries(lanes).map(([name, entries]) => (
							<section className="proj" key={name}>
								<h3 className="lane-title">
									{name} <span className="count-pill">{entries.length}</span>
								</h3>
								{entries.map(({ p, c }) => checkout(p, c, true))}
							</section>
						))}
			</div>
			<div className="side-foot">
				<Button onClick={addLocalFolder}>
					<FolderPlus size={17} aria-hidden />
					添加本地项目
				</Button>
				<Button onClick={() => s.setView("github")}>
					<Download size={17} aria-hidden />
					克隆仓库
				</Button>
				<button className="sidebar-settings" onClick={onSettings}>
					<Settings size={17} aria-hidden />
					设置
				</button>
			</div>
		</aside>
	);
}
