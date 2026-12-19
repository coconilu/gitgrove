import { convertFileSrc } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { marked } from "marked";
import { useEffect, useMemo, useState } from "react";
import * as api from "../api";
import { rewriteLocalImages, sanitizeMarkdownHtml } from "../markdownAssets";
import { useStore } from "../store";

// 已授权的目录缓存：asset protocol 作用域是进程级的，同一目录只需授权一次
const allowedDirs = new Set<string>();

type MarkdownProps = { text: string; emptyText?: string } & (
	| { baseDir: string; remoteUrl?: never }
	| { remoteUrl: string; baseDir?: never }
);

// 只有本地文件需要授权目录。远端正文中的链接交给系统浏览器，避免导航离开应用。
export default function MarkdownView({
	text,
	baseDir,
	remoteUrl,
	emptyText,
}: MarkdownProps) {
	const [ready, setReady] = useState(!baseDir || allowedDirs.has(baseDir));
	useEffect(() => {
		if (!baseDir || allowedDirs.has(baseDir)) return;
		let cancelled = false;
		api
			.allowAssetScope(baseDir)
			.then(() => {
				allowedDirs.add(baseDir);
				if (!cancelled) setReady(true);
			})
			.catch(() => {});
		return () => {
			cancelled = true;
		};
	}, [baseDir]);
	const html = useMemo(() => {
		if (!ready) return null;
		const parsed = sanitizeMarkdownHtml(
			marked.parse(text) as string,
			remoteUrl,
		);
		return baseDir
			? rewriteLocalImages(parsed, baseDir, convertFileSrc)
			: parsed;
	}, [text, baseDir, ready, remoteUrl]);
	if (html === null) return <div className="card md" />;
	if (emptyText && !html.trim()) return <p className="muted">{emptyText}</p>;
	return (
		<div
			className="card md"
			onClick={(event) => {
				if (remoteUrl === undefined || !(event.target instanceof Element))
					return;
				const link = event.target.closest("a[href]");
				if (!(link instanceof HTMLAnchorElement)) return;
				event.preventDefault();
				openUrl(link.href).catch((error) =>
					useStore.getState().toast(String(error)),
				);
			}}
			// biome-ignore lint/security/noDangerouslySetInnerHtml: 已通过 sanitizeMarkdownHtml 白名单过滤
			dangerouslySetInnerHTML={{ __html: html }}
		/>
	);
}
