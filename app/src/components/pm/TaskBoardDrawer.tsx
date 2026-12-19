import { PanelsTopLeft, X } from "lucide-react";
import { useRef, useState } from "react";
import {
	DialogClose,
	DialogContent,
	DialogDescription,
	DialogRoot,
	DialogTitle,
	DialogTrigger,
} from "../ui/dialog";
import { EMPTY_FILTER } from "./model";
import PmPanel, { type PmView } from "./PmPanel";

export default function TaskBoardDrawer() {
	// 视图和筛选保留在应用层，关闭抽屉不重置，也不写入各项目的导航历史。
	const [view, setView] = useState<PmView>("board");
	const [filter, setFilter] = useState(EMPTY_FILTER);
	const drawer = useRef<HTMLDivElement>(null);
	return (
		<DialogRoot>
			<DialogTrigger
				className="board-trigger"
				aria-label="任务看板"
				title="打开全局任务看板"
			>
				<PanelsTopLeft size={17} aria-hidden />
				<span>任务看板</span>
			</DialogTrigger>
			<DialogContent
				className="work-item-drawer task-board-drawer"
				ref={drawer}
				onEscapeKeyDown={(e) => {
					// 首次 Escape 交给 dnd-kit 取消拖动，保留用户所在的抽屉。
					if (drawer.current?.querySelector(".pm-board[data-dragging]"))
						e.preventDefault();
				}}
			>
				<header className="board-drawer-header">
					<PanelsTopLeft size={20} aria-hidden />
					<DialogTitle>任务看板</DialogTitle>
					<DialogDescription>所有项目共享</DialogDescription>
					<DialogClose className="icon-button" aria-label="关闭任务看板">
						<X size={18} aria-hidden />
					</DialogClose>
				</header>
				<PmPanel
					view={view}
					setView={setView}
					filter={filter}
					setFilter={setFilter}
				/>
			</DialogContent>
		</DialogRoot>
	);
}
