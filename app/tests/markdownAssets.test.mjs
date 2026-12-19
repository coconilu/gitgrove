import assert from "node:assert/strict";
import test from "node:test";
import {
	isLocalImageSrc,
	resolveLocalPath,
	rewriteLocalImages,
	sanitizeMarkdownHtml,
} from "../src/markdownAssets.ts";

test("isLocalImageSrc: 相对路径视为本地", () => {
	assert.equal(isLocalImageSrc("docs/assets/icon.png"), true);
	assert.equal(isLocalImageSrc("./a.png"), true);
	assert.equal(isLocalImageSrc("../a.png"), true);
	assert.equal(isLocalImageSrc("/docs/a.png"), true);
});

test("PR 正文：链接解析到 GitHub，不引用 WebView 或本地预览资源", () => {
	const html =
		'<a href="#discussion" target="_self">讨论</a>' +
		'<a href="https://example.org/?a=1&amp;b=2">原文</a>' +
		'<img src="https://github.com/user-attachments/assets/example" onerror="bad()">' +
		'<a href="java&#x09;script:bad()">链接</a>' +
		'<img src="asset://localhost/test.png">' +
		'<img src="http://asset.localhost/test.png">' +
		'<img src="https://asset.localhost/test.png">' +
		'<a href="file:///C:/example">文件</a>';
	const url = "https://github.com/example/repo/pull/5";
	assert.equal(
		sanitizeMarkdownHtml(html, url),
		'<a href="' +
			url +
			'#discussion">讨论</a>' +
			'<a href="https://example.org/?a=1&amp;b=2">原文</a>' +
			'<img src="https://github.com/user-attachments/assets/example">' +
			"<a>链接</a><img><img><img><a>文件</a>",
	);
});

test("isLocalImageSrc: 远程与特殊地址保持不变", () => {
	assert.equal(isLocalImageSrc("https://img.shields.io/badge/x"), false);
	assert.equal(isLocalImageSrc("http://example.com/a.png"), false);
	assert.equal(isLocalImageSrc("//cdn.example.com/a.png"), false);
	assert.equal(isLocalImageSrc("data:image/png;base64,AAAA"), false);
	assert.equal(isLocalImageSrc("asset://localhost/a.png"), false);
	assert.equal(isLocalImageSrc("#anchor"), false);
});

test("resolveLocalPath: 拼接相对路径", () => {
	assert.equal(
		resolveLocalPath("C:/proj/repo", "docs/assets/icon.png"),
		"C:/proj/repo/docs/assets/icon.png",
	);
	assert.equal(
		resolveLocalPath("C:/proj/repo", "./a.png"),
		"C:/proj/repo/a.png",
	);
	assert.equal(
		resolveLocalPath("C:/proj/repo/docs", "../assets/a.png"),
		"C:/proj/repo/assets/a.png",
	);
});

test("resolveLocalPath: Windows 反斜杠基底保持分隔符", () => {
	assert.equal(
		resolveLocalPath("C:\\proj\\repo", "docs/a.png"),
		"C:\\proj\\repo\\docs\\a.png",
	);
});

test("resolveLocalPath: 前导斜杠按基底目录处理", () => {
	assert.equal(
		resolveLocalPath("C:/proj/repo", "/docs/a.png"),
		"C:/proj/repo/docs/a.png",
	);
});

test("resolveLocalPath: 剥离查询串并解码 % 转义", () => {
	assert.equal(resolveLocalPath("C:/proj", "a.png?raw=true"), "C:/proj/a.png");
	assert.equal(resolveLocalPath("C:/proj", "a%20b.png"), "C:/proj/a b.png");
});

test("resolveLocalPath: POSIX 基底保留根斜杠", () => {
	assert.equal(
		resolveLocalPath("/home/u/proj", "docs/a.png"),
		"/home/u/proj/docs/a.png",
	);
});

test("resolveLocalPath: .. 不会越过基底根", () => {
	assert.equal(resolveLocalPath("C:/proj", "../../a.png"), "C:/a.png");
});

test("rewriteLocalImages: 改写相对 src 并保留其他属性", () => {
	const html =
		'<p align="center"><img src="docs/assets/icon.png" width="96" alt="logo" /></p>';
	const out = rewriteLocalImages(html, "C:/proj/repo", (p) => `asset://${p}`);
	assert.equal(
		out,
		'<p align="center"><img src="asset://C:/proj/repo/docs/assets/icon.png" width="96" alt="logo" /></p>',
	);
});

test("rewriteLocalImages: 远程图片与无 src 的 img 不动", () => {
	const html =
		'<img src="https://img.shields.io/badge/x" alt="b"><img src="data:image/png;base64,AA"><img alt="none">';
	assert.equal(
		rewriteLocalImages(html, "C:/proj", (p) => `asset://${p}`),
		html,
	);
});

test("rewriteLocalImages: 单引号与无引号 src", () => {
	const toUrl = (p) => `asset://${p}`;
	assert.equal(
		rewriteLocalImages("<img src='a.png'>", "C:/proj", toUrl),
		"<img src='asset://C:/proj/a.png'>",
	);
	assert.equal(
		rewriteLocalImages("<img src=a.png>", "C:/proj", toUrl),
		'<img src="asset://C:/proj/a.png">',
	);
});

test("rewriteLocalImages: 逐张解析，多张图片互不影响", () => {
	const html =
		'<img src="a.png"><img src="sub/b.png"><img src="//cdn.x/y.png">';
	assert.equal(
		rewriteLocalImages(html, "/repo", (p) => `asset://${p}`),
		'<img src="asset:///repo/a.png"><img src="asset:///repo/sub/b.png"><img src="//cdn.x/y.png">',
	);
});

test("sanitizeMarkdownHtml: 剥离危险标签、事件属性、内联 style 与实体编码的危险协议", () => {
	const dirty =
		'<p onclick="alert(1)" style="position:fixed;inset:0">Hello</p>' +
		"<script>window.__TAURI__.invoke('evil')</script>" +
		"<style>body{display:none}</style>" +
		'<iframe src="https://evil.example"></iframe>' +
		'<embed src="https://evil.example/plugin.swf">' +
		'<svg onload="alert(9)"><circle /></svg>' +
		'<img src="x.png" alt="a > b" onerror="alert(2)">' +
		'<a href="javascript:alert(3)">bad</a>' +
		'<a href="JaVaScRiPt:&#x0a;alert(4)">bad2</a>' +
		'<a href="&#106;&#x61;vascript:alert(5)">bad3</a>' +
		'<a href="java&#x09;script&colon;alert(6)">bad4</a>' +
		'<a href="data:text/html,<script>alert(7)</script>">bad5</a>' +
		'<a href="https://github.com/coconilu/gitgrove?a=1&amp;b=2">good</a>';
	const clean = sanitizeMarkdownHtml(dirty);
	assert.equal(
		clean,
		"<p>Hello</p>" +
			'<img src="x.png" alt="a &gt; b">' +
			'<a href="#">bad</a>' +
			'<a href="#">bad2</a>' +
			'<a href="#">bad3</a>' +
			'<a href="#">bad4</a>' +
			'<a href="#">bad5</a>' +
			'<a href="https://github.com/coconilu/gitgrove?a=1&amp;b=2">good</a>',
	);
});
