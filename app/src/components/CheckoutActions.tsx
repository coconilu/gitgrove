import {
	ChevronDown,
	CircleCheck,
	CircleDashed,
	CircleHelp,
	CircleMinus,
	CircleX,
	Ellipsis,
	GitBranch,
	SquareTerminal,
} from "lucide-react";
import * as api from "../api";
import { pullCheckout } from "../api-sync";
import { CI_LABELS, worktreePath } from "../navigation";
import { useStore } from "../store";
import type {
	CheckoutInfo,
	CiStatus,
	LinkedWorkItem,
	Project,
	Tracking,
} from "../types";
import { trackingText } from "../worktree";
import IconButton from "./IconButton";
import { OpenInMenu } from "./OpenInMenu";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuSeparator,
	DropdownMenuTrigger,
} from "./ui/dropdown-menu";

export function RunIcon({ status }: { status?: CiStatus }) {
	if (!status) return null;
	const Icon =
		status === "ok"
			? CircleCheck
			: status === "fail"
				? CircleX
				: status === "run"
					? CircleDashed
					: status === "unknown"
						? CircleHelp
						: CircleMinus;
	return (
		<Icon
			className={"run-icon " + status}
			size={18}
			aria-label={CI_LABELS[status]}
		/>
	);
}
export function CiBadge({
	status,
	compact = false,
	branch,
}: {
	status: string | null | undefined;
	compact?: boolean;
	branch?: string;
}) {
	const label = CI_LABELS[status ?? "unknown"] ?? "状态未知";
	return (
		<span
			className={"ci-badge " + (status ?? "unknown")}
			title={
				branch
					? "分支 " + branch + " 最近一次 GitHub Actions 运行：" + label
					: "最近 Actions 运行：" + label
			}
		>
			<span className={"ci " + (status ?? "unknown")} aria-hidden="true" />
			<span>
				{branch ? "分支 · " : ""}
				{compact && status === "none" ? "无运行" : label}
			</span>
		</span>
	);
}
export function LinkBadge({
	p,
	c,
	link,
}: {
	p: Project;
	c: CheckoutInfo;
	link: LinkedWorkItem | null;
}) {
	if (!link) return null;
	return (
		<button
			className={"badge " + (link.type === "issue" ? "b-issue" : "b-pr")}
			title={link.title}
			onClick={(e) => {
				e.stopPropagation();
				const state = useStore.getState();
				state.setSel({ kind: "checkout", cid: c.id });
				state.setTab(link.type === "issue" ? "Issues" : "Pull Requests");
				state.setView("projects");
				state.setWorkItemFocus({
					pid: p.id,
					number: link.number,
					type: link.type,
				});
			}}
		>
			{link.type === "issue" ? "Issue" : "PR"} #{link.number}
		</button>
	);
}
export function abText(tracking: Tracking) {
	return (
		<span className="ab" title="相对上次获取的上游分支">
			<span className={tracking.behind ? "down" : tracking.ahead ? "up" : ""}>
				{trackingText(tracking)}
			</span>
		</span>
	);
}
export function canCreatePr(p: Project, c: CheckoutInfo) {
	return (
		!!p.providerIdentity &&
		!!c.branch &&
		c.branch !== p.defaultBranch &&
		c.upstream !== "detached" &&
		c.linkedWorkItem?.type !== "pr"
	);
}

export function useCoOps(p: Project) {
	const { openDialog, refreshProjects, toast } = useStore();
	return {
		del: (c: CheckoutInfo) =>
			openDialog({
				kind: "confirm",
				title: "删除工作树 " + c.branch + "？",
				danger: true,
				okText: "移入回收站",
				message:
					c.path +
					"\n将此工作树的文件移入回收站。主仓库和其他工作树不会删除；请先确认没有需要保留的未提交工作。",
				onSubmit: async () => {
					await api.removeWorktree(p.id, c.path, true);
					await refreshProjects();
					toast("工作树已移入回收站");
				},
			}),
		lock: async (c: CheckoutInfo) => {
			try {
				await api.lockWorktree(c.path, !c.isLocked);
				await refreshProjects();
			} catch (e) {
				toast(String(e));
			}
		},
		pull: async (c: CheckoutInfo) => {
			try {
				await pullCheckout(c.path);
				await refreshProjects();
				toast("已拉取最新提交：" + c.branch);
			} catch (e) {
				toast(String(e));
			}
		},
		createPr: (c: CheckoutInfo) => {
			const { statusMaps, statusErrors } = useStore.getState();
			const count = !statusErrors[c.id]
				? statusMaps[c.id]?.changes.length
				: undefined;
			openDialog({
				kind: "prompt",
				title: "创建 Pull Request",
				message: [
					`${p.providerIdentity?.owner}/${p.name} · ${c.branch} → ${p.defaultBranch}`,
					"将推送到 origin，再创建 PR。未提交的改动不会包含在内。",
					count ? `当前有 ${count} 个文件尚未提交。` : "",
				]
					.filter(Boolean)
					.join("\n"),
				okText: "推送并创建 PR",
				validate: (_, values) =>
					values.title.trim() ? null : "请填写 PR 标题",
				fields: [
					{
						name: "title",
						label: "标题",
						defaultValue: c.linkedWorkItem?.title ?? c.branch,
						required: true,
					},
					{
						name: "body",
						label: "说明",
						type: "textarea",
						defaultValue:
							c.linkedWorkItem?.type === "issue"
								? "Closes #" + c.linkedWorkItem.number
								: "",
					},
				],
				onSubmit: async (_, values) => {
					const url = await api.createPr(
						p.id,
						c.path,
						c.branch,
						p.defaultBranch,
						values.title.trim(),
						values.body,
					);
					toast("PR 已创建：" + url);
					const state = useStore.getState();
					state.setTab("Pull Requests");
					const number = Number(url.match(/\/pull\/(\d+)/)?.[1]);
					if (number) state.setWorkItemFocus({ pid: p.id, type: "pr", number });
					void state.refreshProjects();
				},
			});
		},
	};
}
export function CheckoutSwitcher({ p, c }: { p: Project; c: CheckoutInfo }) {
	const setSel = useStore((s) => s.setSel);
	return (
		<DropdownMenu>
			<DropdownMenuTrigger
				className="checkout-switcher"
				aria-label={"切换工作树，当前 " + c.branch}
				title={c.branch}
			>
				<GitBranch size={18} aria-hidden />
				<span>{c.branch}</span>
				<ChevronDown size={16} aria-hidden />
			</DropdownMenuTrigger>
			<DropdownMenuContent>
				{p.checkouts.map((co) => (
					<DropdownMenuItem
						key={co.id}
						onSelect={() => setSel({ kind: "checkout", cid: co.id })}
					>
						{co.branch}
						{co.id === c.id ? " · 当前" : co.isPrimary ? " · 主工作区" : ""}
					</DropdownMenuItem>
				))}
				<DropdownMenuSeparator />
				<DropdownMenuItem onSelect={() => newWorktree(p)}>
					新建工作树
				</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>
	);
}
export function CheckoutActions({ p, c }: { p: Project; c: CheckoutInfo }) {
	const ops = useCoOps(p);
	const toast = useStore((s) => s.toast);
	const setTab = useStore((s) => s.setTab);
	return (
		<div className="checkout-actions">
			{c.behind > 0 && (
				<button
					className="btn"
					title="git pull --ff-only；分叉不能快进时会提示 git 报错"
					onClick={() => ops.pull(c)}
				>
					拉取
				</button>
			)}
			<OpenInMenu
				quickEditor
				key={c.path}
				path={c.path}
				githubUrl={
					p.providerIdentity?.provider === "github"
						? `https://github.com/${p.providerIdentity.owner}/${p.providerIdentity.repo}`
						: undefined
				}
			/>
			<IconButton
				icon={SquareTerminal}
				label="在终端打开"
				onClick={() =>
					api.openInTerminal(c.path).catch((e) => toast(String(e)))
				}
			/>
			<DropdownMenu>
				<DropdownMenuTrigger
					className="icon-button checkout-more"
					aria-label={"更多工作树操作：" + c.branch}
				>
					<Ellipsis size={19} aria-hidden />
				</DropdownMenuTrigger>
				<DropdownMenuContent>
					<DropdownMenuItem onSelect={() => setTab("Worktrees & Branches")}>
						管理工作树与分支
					</DropdownMenuItem>
					<DropdownMenuItem
						onSelect={() =>
							api.revealInExplorer(c.path).catch((e) => toast(String(e)))
						}
					>
						在文件管理器显示
					</DropdownMenuItem>
					{canCreatePr(p, c) && (
						<DropdownMenuItem onSelect={() => ops.createPr(c)}>
							推送并创建 PR
						</DropdownMenuItem>
					)}
					{!c.isPrimary && (
						<>
							<DropdownMenuSeparator />
							<DropdownMenuItem onSelect={() => ops.lock(c)}>
								{c.isLocked ? "解锁工作树" : "锁定工作树"}
							</DropdownMenuItem>
							<DropdownMenuItem
								className="danger-text"
								disabled={c.isLocked}
								onSelect={() => ops.del(c)}
							>
								删除工作树…
							</DropdownMenuItem>
						</>
					)}
				</DropdownMenuContent>
			</DropdownMenu>
		</div>
	);
}
export function newWorktree(p: Project) {
	const state = useStore.getState();
	state.openDialog({
		kind: "prompt",
		title: "新建工作树",
		placeholder: "新分支名，例如 feat/my-change",
		message: "为当前项目创建独立工作目录。",
		okText: "创建工作树",
		describe: (v) =>
			"基础分支：" +
			p.defaultBranch +
			"\n目标目录：" +
			(v.trim() ? worktreePath(p.localPath, v.trim()) : "输入分支名后显示"),
		validate: (v) =>
			!v.trim()
				? "请输入分支名"
				: /\s/.test(v.trim())
					? "分支名不能包含空格"
					: null,
		onSubmit: async (v) => {
			const co = await api.createWorktree(
				p.id,
				v.trim(),
				p.defaultBranch,
				true,
				null,
			);
			await state.refreshProjects();
			state.setSel({ kind: "checkout", cid: co.id });
			state.setTab("Overview");
			state.setView("projects");
			state.toast("工作树已创建：" + co.branch);
		},
	});
}
export function addLocalFolder() {
	const state = useStore.getState();
	state.openDialog({
		kind: "prompt",
		title: "添加本地项目",
		placeholder: "现有 Git 仓库的完整路径",
		message:
			"添加已存在的 Git 仓库；关联 GitHub 的项目还可查看 Issues、PR 和 Actions。",
		okText: "添加项目",
		validate: (v) => (v.trim() ? null : "请输入仓库目录"),
		onSubmit: async (v) => {
			const project = await api.addExistingProject(v.trim());
			await state.refreshProjects();
			state.setSel({ kind: "project", pid: project.id });
			state.setTab("Overview");
			state.setView("projects");
			state.toast("已打开项目 " + project.name);
		},
	});
}
