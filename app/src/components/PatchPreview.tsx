import { useEffect, useMemo, useRef } from "react";
import * as api from "../api";
import { patchLines } from "../patch";
import type { CheckoutInfo, DiffSection, DiffTarget } from "../types";
import { ResourceState, useResource } from "./ResourceState";

const sectionLabels = {
	commit: "提交差异",
	staged: "已暂存",
	unstaged: "未暂存",
	untracked: "未跟踪",
};

function Section({ section }: { section: DiffSection }) {
	const { rows, more } = useMemo(
		() => patchLines(section.text),
		[section.text],
	);
	return (
		<section className="patch-section" aria-label={sectionLabels[section.kind]}>
			{section.kind !== "commit" && (
				<div className="patch-label">{sectionLabels[section.kind]}</div>
			)}
			<div className="patch-lines">
				{rows.map((line, i) => (
					<div key={i} className={"patch-line " + line.kind}>
						{line.kind !== "file" && (
							<>
								<span aria-hidden>{line.before}</span>
								<span aria-hidden>{line.after}</span>
							</>
						)}
						<code>{line.text}</code>
					</div>
				))}
			</div>
			{(more || section.truncated) && (
				<p className="patch-limit">
					仅展示部分差异，完整内容请在编辑器中查看。
				</p>
			)}
		</section>
	);
}

export default function PatchPreview({
	projectId,
	c,
	target,
	refreshKey,
}: {
	projectId: string;
	c: CheckoutInfo;
	target: DiffTarget;
	refreshKey?: unknown;
}) {
	const result = useResource(
		JSON.stringify(["patch", projectId, c.id, c.branch, target]),
		() => api.checkoutPatch(projectId, c.path, target),
		{ refreshKey },
	);
	const preview = useRef<HTMLDivElement>(null);
	const ready = !result.loading;
	useEffect(() => {
		if (ready) preview.current?.scrollIntoView({ block: "nearest" });
	}, [ready]);
	return (
		<div className="patch-preview" ref={preview}>
			{result.loading || result.error ? (
				<ResourceState
					loading={result.loading}
					error={result.error}
					onRetry={result.reload}
				/>
			) : !result.data?.length ? (
				<p className="patch-limit">暂无可显示的差异。</p>
			) : (
				result.data.map((section) => (
					<Section key={section.kind} section={section} />
				))
			)}
		</div>
	);
}
