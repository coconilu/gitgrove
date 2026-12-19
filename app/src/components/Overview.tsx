import { openUrl } from "@tauri-apps/plugin-opener";
import {
	ArrowDown,
	ArrowUp,
	ArrowUpRight,
	BookOpen,
	Check,
	ChevronRight,
	CircleDot,
	Copy,
	FileDiff,
	FolderOpen,
	GitBranch,
	GitCommitHorizontal,
	GitPullRequest,
	Layers,
	RefreshCw,
} from "lucide-react";
import { useState } from "react";
import * as api from "../api";
import { activeCheckout, CI_LABELS } from "../navigation";
import { useStore } from "../store";
import type { BranchRun, CheckoutInfo, Project } from "../types";
import { branchRun, trackingText } from "../worktree";
import {
	canCreatePr,
	LinkBadge,
	newWorktree,
	RunIcon,
	useCoOps,
} from "./CheckoutActions";
import IconButton from "./IconButton";
import MarkdownView from "./MarkdownView";
import { relTime } from "./MyGitHub";
import { ResourceState, useResource } from "./ResourceState";

function copy(value: string, label: string) {
	const toast = useStore.getState().toast;
	navigator.clipboard.writeText(value).then(
		() => toast(label + "已复制"),
		(e) => toast(String(e)),
	);
}

function RecentCommits({ c }: { c: CheckoutInfo }) {
	const [page, setPage] = useState<number | null>(null);
	const size = page === null ? 3 : 20;
	const offset = (page ?? 0) * size;
	const result = useResource(
		JSON.stringify(["commits", c.id, c.branch, offset, size]),
		() => api.checkoutCommits(c.path, offset, size + 1),
		{ refreshKey: c },
	);
	const list = result.data ?? [];
	return (
		<section className="overview-history">
			<div className="overview-heading">
				<h3>最近提交</h3>
				{(list.length > size || page !== null) && (
					<button
						className="overview-link"
						onClick={() => setPage(page === null ? 0 : null)}
					>
						{page === null ? "查看全部" : "收起"}
					</button>
				)}
			</div>
			{result.error ? (
				<ResourceState error={result.error} onRetry={result.reload} />
			) : !list.length ? (
				<p className="muted" role="status">
					{result.loading ? "读取提交中…" : "暂无提交"}
				</p>
			) : (
				<ol className="commit-list">
					{list.slice(0, size).map((commit) => {
						const date = new Date(commit.timestamp * 1000).toISOString();
						return (
							<li key={commit.sha}>
								<GitCommitHorizontal size={19} aria-hidden />
								<span className="commit-subject" title={commit.subject}>
									{commit.subject || "（无提交说明）"}
								</span>
								<button
									className="overview-link"
									title={"复制提交哈希 " + commit.sha}
									onClick={() => copy(commit.sha, "提交哈希")}
								>
									{commit.sha.slice(0, 7)}
								</button>
								<time dateTime={date} title={new Date(date).toLocaleString()}>
									{relTime(date)}
								</time>
							</li>
						);
					})}
				</ol>
			)}
			{page !== null && (page > 0 || list.length > size) && (
				<div className="ops">
					<button
						className="btn sm"
						disabled={page === 0 || result.loading}
						onClick={() => setPage(page - 1)}
					>
						上一页
					</button>
					<span>第 {page + 1} 页</span>
					<button
						className="btn sm"
						disabled={list.length <= size}
						onClick={() => setPage(page + 1)}
					>
						下一页
					</button>
				</div>
			)}
		</section>
	);
}

function Readme({ c }: { c: CheckoutInfo }) {
	const file = useResource(
		c.id + ":readme:" + c.branch,
		async () => {
			const files = await api.readDir(c.path);
			const name = files.find(
				(f) => !f.isDir && f.name.toLowerCase() === "readme.md",
			)?.name;
			if (!name) return null;
			return api.readFilePreview(c.path + "/" + name);
		},
		{ refreshKey: c },
	);
	if (file.loading || file.error)
		return (
			<ResourceState
				loading={file.loading}
				error={file.error}
				onRetry={file.reload}
			/>
		);
	if (!file.data || file.data.isBinary)
		return <p className="muted">主工作区没有可预览的 README.md。</p>;
	return (
		<>
			<MarkdownView text={file.data.text} baseDir={c.path} />
			{file.data.truncated && (
				<p className="muted">文件较长，仅显示部分内容。</p>
			)}
		</>
	);
}

function RunSummary({
	entry,
	c,
	p,
}: {
	entry?: BranchRun;
	c: CheckoutInfo;
	p: Project;
}) {
	const { refreshCi, toast } = useStore();
	const run = entry?.run;
	if (c.upstream === "detached" || !c.branch) return null;
	const label = entry ? CI_LABELS[entry.status ?? "unknown"] : "读取中…";
	return (
		<section
			className={"overview-run " + (entry?.status ?? "")}
			aria-label="当前分支最近一次 Actions 运行"
		>
			<RunIcon status={entry?.status} />
			<div className="grow">
				<div className="run-title">
					<strong>CI {label}</strong>
					<span title={c.branch}>{c.branch}</span>
					{run && <span>#{run.runNumber}</span>}
				</div>
				{run && (
					<div className="run-meta">
						<span title={run.name}>{run.name}</span>
						<time dateTime={run.createdAt}>{relTime(run.createdAt)}</time>
					</div>
				)}
				{entry?.error && (
					<p className="muted" role="alert">
						{entry.error}
					</p>
				)}
			</div>
			{run?.url ? (
				<button
					className="btn"
					onClick={() => openUrl(run.url).catch((e) => toast(String(e)))}
				>
					{entry?.status === "fail" ? "查看失败日志" : "查看运行"}{" "}
					<ArrowUpRight size={17} aria-hidden />
				</button>
			) : (
				entry && (
					<button className="btn" onClick={() => refreshCi(p)}>
						重新检查
					</button>
				)
			)}
		</section>
	);
}

function CheckoutOverview({ p, c }: { p: Project; c: CheckoutInfo }) {
	const {
		auth,
		ci,
		statusMaps,
		statusErrors,
		showFiles,
		setTab,
		projectsLoading,
		refreshProjects,
		setWorkItemFocus,
	} = useStore();
	const ops = useCoOps(p);
	const [readmeOpen, setReadmeOpen] = useState(false);
	const gh = auth?.loggedIn ? p.providerIdentity : null;
	const link = c.linkedWorkItem;
	const primary = p.checkouts.find((co) => co.isPrimary);
	const main = primary && branchRun(ci, primary);
	const changes = statusErrors[c.id]
		? undefined
		: statusMaps[c.id]?.changes.length;
	const summary = useResource(
		JSON.stringify(["overview", auth?.login, c.id, c.branch, link?.number]),
		() =>
			gh
				? api.projectOverview(gh.owner, gh.repo, c.branch, link?.number ?? null)
				: Promise.resolve(null),
		{ refreshKey: p },
	);
	const linked = summary.data?.linked;
	const pr = link?.type === "pr" ? link.number : summary.data?.branchPr;
	const title =
		linked?.title || link?.title || (c.isPrimary ? p.name : c.branch);
	const TrackIcon = c.behind
		? ArrowDown
		: c.ahead
			? ArrowUp
			: c.upstream === "tracked"
				? Check
				: GitBranch;
	return (
		<div className="overview">
			<section className="overview-task">
				<div className="task-kind">
					{link ? (
						<>
							{link.type === "issue" ? (
								<CircleDot size={19} aria-hidden />
							) : (
								<GitPullRequest size={19} aria-hidden />
							)}
							<LinkBadge p={p} c={c} link={link} />
							{linked && (
								<span
									className={"task-state" + (linked.closed ? " closed" : "")}
								>
									{linked.merged ? "已合并" : linked.closed ? "已关闭" : "开放"}
								</span>
							)}
						</>
					) : (
						<>
							<GitBranch size={18} aria-hidden />
							{c.isPrimary ? "主工作区" : "当前工作树"} · {c.branch}
						</>
					)}
					<IconButton
						icon={RefreshCw}
						label="刷新概览"
						busy={projectsLoading}
						onClick={() => refreshProjects()}
					/>
				</div>
				<h2>{title}</h2>
				<div className="overview-path">
					<FolderOpen size={18} aria-hidden />
					<span title={c.path}>{c.path}</span>
					<IconButton
						label="复制工作树路径"
						icon={Copy}
						onClick={() => copy(c.path, "路径")}
					/>
				</div>
				<div className="overview-info">
					<button className="changes-link" onClick={() => showFiles("changes")}>
						<FileDiff size={18} aria-hidden />
						{statusErrors[c.id]
							? "改动读取失败"
							: changes === undefined
								? "读取改动中…"
								: changes
									? `${changes} 个文件已修改`
									: "工作区干净"}
					</button>
					<span className="tracking-info" title="相对上次获取的上游分支">
						<TrackIcon size={18} aria-hidden />
						{trackingText(c)}
					</span>
					{gh && pr ? (
						<button
							className="btn"
							onClick={() => {
								setTab("Pull Requests");
								setWorkItemFocus({ type: "pr", pid: p.id, number: pr });
							}}
						>
							<GitPullRequest size={17} aria-hidden />
							查看 PR #{pr}
						</button>
					) : gh && canCreatePr(p, c) ? (
						<button
							className="btn"
							disabled={summary.loading}
							onClick={() => ops.createPr(c)}
						>
							<GitPullRequest size={17} aria-hidden />
							推送并创建 PR
						</button>
					) : (
						<button className="btn" onClick={() => newWorktree(p)}>
							<GitBranch size={17} aria-hidden />
							新建工作树
						</button>
					)}
				</div>
			</section>
			{gh && <RunSummary entry={branchRun(ci, c)} c={c} p={p} />}
			<RecentCommits c={c} />
			<section className="overview-repo">
				<h3>仓库概况</h3>
				<div className="repo-summary">
					<button onClick={() => setTab("Worktrees & Branches")}>
						<Layers size={17} aria-hidden />
						{p.checkouts.length} 个工作区
					</button>
					{gh && (
						<>
							<button onClick={() => setTab("Issues")}>
								<CircleDot size={17} aria-hidden />
								{summary.loading ? "…" : (summary.data?.issues ?? "—")} 个开放
								Issue
							</button>
							<button onClick={() => setTab("Pull Requests")}>
								<GitPullRequest size={17} aria-hidden />
								{summary.loading ? "…" : (summary.data?.prs ?? "—")} 个开放 PR
							</button>
							{primary?.branch && primary.upstream !== "detached" && (
								<button
									onClick={() => setTab("Actions")}
									title={primary.branch + " 最近一次 Actions"}
								>
									<RunIcon status={main?.status} />
									<span>
										{primary.branch}{" "}
										{main?.status === "ok"
											? "通过"
											: main?.status
												? CI_LABELS[main.status]
												: "读取中…"}
									</span>
								</button>
							)}
						</>
					)}
					{!gh && <button onClick={() => setTab("Projects")}>任务看板</button>}
				</div>
				{summary.error && (
					<div role="alert" className="inline-error">
						仓库统计读取失败，{summary.error}{" "}
						<button className="btn sm" onClick={summary.reload}>
							重试
						</button>
					</div>
				)}
				{primary && (
					<>
						<button
							className="readme-toggle"
							aria-expanded={readmeOpen}
							onClick={() => setReadmeOpen(!readmeOpen)}
						>
							<BookOpen size={18} aria-hidden /> README.md{" "}
							<span>{primary.branch}</span>
							<ChevronRight size={18} aria-hidden />
						</button>
						{readmeOpen && <Readme c={primary} />}
					</>
				)}
			</section>
		</div>
	);
}

export default function Overview({ p }: { p: Project }) {
	const sel = useStore((s) => s.sel);
	const checkout = activeCheckout([p], sel);
	if (!checkout)
		return (
			<ResourceState
				title="工作区不可用"
				detail={p.localPath + " · 请确认目录仍然存在，或刷新项目列表。"}
			/>
		);
	return (
		<CheckoutOverview
			p={p}
			c={checkout.c}
			key={checkout.c.id + ":" + checkout.c.branch}
		/>
	);
}
