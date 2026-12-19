// Markdown 里的本地资源路径：把相对图片 src 解析为基于 Markdown 文件目录的绝对路径，
// 供 asset protocol（convertFileSrc）加载。GitHub 在线上渲染时做同样的重写。

// 带 scheme（https:、data:、asset: 等）、协议相对（//host/x）和页内锚点（#x）都不是本地路径
const REMOTE_RE = /^([a-z][a-z0-9+.-]*:|\/\/|#)/i;

export function isLocalImageSrc(src: string): boolean {
	return !REMOTE_RE.test(src);
}

export function resolveLocalPath(baseDir: string, src: string): string {
	const queryless = src.split(/[?#]/, 1)[0];
	let decoded = queryless;
	try {
		decoded = decodeURIComponent(queryless);
	} catch {
		// 含非法 % 转义时按原样处理
	}
	const sep = baseDir.includes("\\") ? "\\" : "/";
	const root = baseDir.startsWith("\\\\")
		? "\\\\"
		: baseDir.startsWith("/")
			? "/"
			: "";
	const parts = baseDir.split(/[\\/]+/).filter((s) => s.length > 0);
	for (const seg of decoded.replace(/^\/+/, "").split("/")) {
		if (seg === "" || seg === ".") continue;
		if (seg === "..") {
			if (parts.length > 1) parts.pop();
			continue;
		}
		parts.push(seg);
	}
	return root + parts.join(sep);
}

// 在 HTML 字符串层面改写 <img> 的相对 src（React 19 重渲染会按引用比较
// dangerouslySetInnerHTML 并重置 innerHTML，事后改 DOM 会被覆盖）
const IMG_TAG_RE = /<img\b[^>]*?>/gi;
const SRC_ATTR_RE = /\bsrc\s*=\s*("([^"]*)"|'([^']*)'|([^\s>]+))/i;

export function rewriteLocalImages(
	html: string,
	baseDir: string,
	toUrl: (absPath: string) => string,
): string {
	return html.replace(IMG_TAG_RE, (tag) => {
		const m = SRC_ATTR_RE.exec(tag);
		if (!m) return tag;
		const src = m[2] ?? m[3] ?? m[4] ?? "";
		if (!isLocalImageSrc(src)) return tag;
		const url = toUrl(resolveLocalPath(baseDir, src));
		const quote = m[1].startsWith("'") ? "'" : '"';
		return tag.replace(SRC_ATTR_RE, `src=${quote}${url}${quote}`);
	});
}

const FORBIDDEN_CONTAINERS = new Set([
	"script",
	"style",
	"iframe",
	"object",
	"applet",
	"form",
	"svg",
	"math",
	"template",
	"textarea",
	"title",
	"noscript",
	"noframes",
	"xmp",
	"plaintext",
]);

const ALLOWED_TAGS = new Set([
	"p",
	"br",
	"hr",
	"h1",
	"h2",
	"h3",
	"h4",
	"h5",
	"h6",
	"blockquote",
	"pre",
	"code",
	"ul",
	"ol",
	"li",
	"dl",
	"dt",
	"dd",
	"table",
	"thead",
	"tbody",
	"tfoot",
	"tr",
	"th",
	"td",
	"a",
	"img",
	"strong",
	"b",
	"em",
	"i",
	"u",
	"s",
	"del",
	"ins",
	"mark",
	"sub",
	"sup",
	"small",
	"kbd",
	"samp",
	"var",
	"q",
	"cite",
	"abbr",
	"dfn",
	"time",
	"details",
	"summary",
	"figure",
	"figcaption",
	"span",
	"div",
	"section",
	"article",
	"header",
	"footer",
	"input",
]);

const VOID_TAGS = new Set(["br", "hr", "img", "input"]);

const GLOBAL_ATTRS = new Set(["id", "title", "lang", "dir", "align"]);
const TAG_ATTRS: Record<string, Set<string>> = {
	a: new Set(["href", "target", "rel"]),
	img: new Set(["src", "alt", "width", "height", "loading"]),
	th: new Set(["colspan", "rowspan", "align", "scope"]),
	td: new Set(["colspan", "rowspan", "align"]),
	ol: new Set(["start", "reversed", "type"]),
	li: new Set(["value"]),
	details: new Set(["open"]),
	input: new Set(["type", "checked", "disabled"]),
};

function decodeHtmlEntities(input: string): string {
	return input
		.replace(/&#x([0-9a-f]+);?/gi, (_, hex) => {
			const cp = Number.parseInt(hex, 16);
			return Number.isFinite(cp) && cp >= 0 && cp <= 0x10ffff
				? String.fromCodePoint(cp)
				: "";
		})
		.replace(/&#(\d+);?/g, (_, dec) => {
			const cp = Number.parseInt(dec, 10);
			return Number.isFinite(cp) && cp >= 0 && cp <= 0x10ffff
				? String.fromCodePoint(cp)
				: "";
		})
		.replace(/&(colon|tab|newline|amp|lt|gt|quot|apos);/gi, (m, name) => {
			switch (name.toLowerCase()) {
				case "colon":
					return ":";
				case "tab":
					return "\t";
				case "newline":
					return "\n";
				case "amp":
					return "&";
				case "lt":
					return "<";
				case "gt":
					return ">";
				case "quot":
					return '"';
				case "apos":
					return "'";
				default:
					return m;
			}
		});
}

function isSafeUri(raw: string, isImage: boolean): boolean {
	const decoded = decodeHtmlEntities(raw);
	let cleaned = "";
	for (let i = 0; i < decoded.length; i++) {
		const code = decoded.charCodeAt(i);
		if (code > 0x20) cleaned += decoded[i];
	}
	const lower = cleaned.toLowerCase();
	if (
		lower.startsWith("javascript:") ||
		lower.startsWith("vbscript:") ||
		lower.startsWith("data:text/") ||
		lower.startsWith("data:application/") ||
		lower.startsWith("data:image/svg")
	) {
		return false;
	}
	if (!REMOTE_RE.test(cleaned)) {
		return true;
	}
	if (cleaned.startsWith("#")) {
		return true;
	}
	if (
		lower.startsWith("https://") ||
		lower.startsWith("http://") ||
		lower.startsWith("mailto:") ||
		lower.startsWith("asset:")
	) {
		return true;
	}
	if (
		isImage &&
		(/^data:image\/(png|jpe?g|gif|webp|bmp|ico|avif)[;,]/i.test(lower) ||
			lower.startsWith("//"))
	) {
		return true;
	}
	return false;
}

/** 在尊重引号的前提下定位标签结束 `>`，未闭合返回 -1 */
function findTagEnd(html: string, start: number): number {
	let quote: string | null = null;
	for (let i = start + 1; i < html.length; i++) {
		const ch = html[i];
		if (quote) {
			if (ch === quote) quote = null;
		} else if (ch === '"' || ch === "'") {
			quote = ch;
		} else if (ch === ">") {
			return i;
		}
	}
	return -1;
}

function parseAttributes(raw: string): Array<[string, string]> {
	const out: Array<[string, string]> = [];
	let i = 0;
	while (i < raw.length) {
		while (i < raw.length && /[\s/]/.test(raw[i])) i++;
		if (i >= raw.length) break;
		const nameStart = i;
		while (i < raw.length && !/[\s=/]/.test(raw[i])) i++;
		const name = raw.slice(nameStart, i).toLowerCase();
		if (!name) break;
		while (i < raw.length && /\s/.test(raw[i])) i++;
		let value = "";
		if (raw[i] === "=") {
			i++;
			while (i < raw.length && /\s/.test(raw[i])) i++;
			const q = raw[i];
			if (q === '"' || q === "'") {
				i++;
				const valStart = i;
				while (i < raw.length && raw[i] !== q) i++;
				value = raw.slice(valStart, i);
				if (i < raw.length) i++;
			} else {
				const valStart = i;
				while (i < raw.length && !/\s/.test(raw[i])) i++;
				value = raw.slice(valStart, i);
			}
		}
		out.push([name, decodeHtmlEntities(value)]);
	}
	return out;
}

function escapeAttr(val: string): string {
	return val
		.replaceAll("&", "&amp;")
		.replaceAll('"', "&quot;")
		.replaceAll("<", "&lt;")
		.replaceAll(">", "&gt;");
}

// 远端正文不能解析到 WebView 自身或读本地预览已获授权的 asset 资源。
function remoteMarkdownUrl(raw: string, base: string, image: boolean) {
	try {
		const url = new URL(raw, base);
		if (url.protocol !== "https:" && (image || url.protocol !== "http:"))
			return null;
		if (url.hostname === "localhost" || url.hostname.endsWith(".localhost"))
			return null;
		return url.href;
	} catch {
		return null;
	}
}

/**
 * 基于引号感知词法扫描与标签/属性白名单的 Markdown HTML 消毒器：
 * - 正确处理属性值引号内含 `>` 的情况，不会提前截断标签；
 * - 仅放行白名单标签与白名单属性（剥离所有 on* 事件、style、form、script、iframe、svg 等）；
 * - 对 href/src 先做 HTML 字符实体解码（含十进制/十六进制实体）再校验协议白名单。
 */
export function sanitizeMarkdownHtml(html: string, remoteUrl?: string): string {
	let out = "";
	let i = 0;
	let skipUntilTag: string | null = null;

	while (i < html.length) {
		const lt = html.indexOf("<", i);
		if (lt === -1) {
			if (!skipUntilTag) out += html.slice(i);
			break;
		}
		if (!skipUntilTag && lt > i) {
			out += html.slice(i, lt);
		}
		if (html.startsWith("<!--", lt)) {
			const endComment = html.indexOf("-->", lt + 4);
			i = endComment === -1 ? html.length : endComment + 3;
			continue;
		}
		const gt = findTagEnd(html, lt);
		if (gt === -1) {
			// 未闭合的残缺标签直接丢弃
			break;
		}
		const inner = html.slice(lt + 1, gt).trim();
		i = gt + 1;
		if (!inner || inner.startsWith("!") || inner.startsWith("?")) {
			continue;
		}
		const isClosing = inner.startsWith("/");
		const body = isClosing ? inner.slice(1).trim() : inner;
		const m = /^([a-zA-Z][a-zA-Z0-9-]*)/.exec(body);
		if (!m) continue;
		const tag = m[1].toLowerCase();

		if (skipUntilTag) {
			if (isClosing && tag === skipUntilTag) {
				skipUntilTag = null;
			}
			continue;
		}
		if (FORBIDDEN_CONTAINERS.has(tag)) {
			const selfClosing = !isClosing && inner.endsWith("/");
			if (!isClosing && !selfClosing) {
				skipUntilTag = tag;
			}
			continue;
		}
		if (!ALLOWED_TAGS.has(tag)) {
			continue;
		}
		if (isClosing) {
			if (!VOID_TAGS.has(tag)) {
				out += `</${tag}>`;
			}
			continue;
		}

		const attrs = parseAttributes(body.slice(m[0].length));
		if (tag === "input") {
			const typeAttr = attrs.find(([k]) => k === "type")?.[1]?.toLowerCase();
			if (typeAttr !== "checkbox") continue;
			const checked = attrs.some(([k]) => k === "checked");
			out += `<input type="checkbox" disabled${checked ? " checked" : ""}>`;
			continue;
		}

		const allowedForTag = TAG_ATTRS[tag];
		let attrStr = "";
		for (const [k, v] of attrs) {
			if (!GLOBAL_ATTRS.has(k) && !allowedForTag?.has(k)) continue;
			if (remoteUrl !== undefined && k === "target") continue;
			if (k === "href" || k === "src") {
				if (remoteUrl !== undefined) {
					const url = remoteMarkdownUrl(v, remoteUrl, k === "src");
					if (url) attrStr += ` ${k}="${escapeAttr(url)}"`;
					continue;
				}
				if (!isSafeUri(v, k === "src")) {
					if (k === "href") attrStr += ' href="#"';
					continue;
				}
			}
			attrStr += ` ${k}="${escapeAttr(v)}"`;
		}
		out += `<${tag}${attrStr}>`;
	}
	return out;
}
