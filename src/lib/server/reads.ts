/**
 * The CLI's reads (ADR 0007): a List's Tasks, one Task, the Priority View and the Agenda, as the
 * `/api` endpoints answer them. Every Task carries its `shortId` (`#lib/server/references`), and
 * is otherwise a `SerializedTask`. They are computed with the domain modules the browser uses, so
 * the CLI shows what the app shows.
 */
import { agenda, type AgendaRange } from '#lib/domain/agenda.js';
import type { Viewer } from '#lib/domain/date-display.js';
import { serializeList, type SerializedList } from '#lib/domain/lists.js';
import { priorityGroup } from '#lib/domain/priority-view.js';
import { sortTasks } from '#lib/domain/sorting.js';
import { completedTasksOf, openTasksOf, PRIORITIES, serializeTask } from '#lib/domain/tasks.js';
import type { Priority, SerializedTask, Task } from '#lib/domain/tasks.js';
import { subtasksOf } from '#lib/domain/subtasks.js';
import { getList } from './lists.js';
import { listShortIds, taskShortIds } from './references.js';
import type { UserScope } from './scope.js';
import { getListTasks, getOpenTasks, getPriorityViewTasks, getTask } from './tasks.js';

/** A Task as the CLI reads it. */
export type TaskRead = SerializedTask & { shortId: string };

/** A top-level Task with its Subtasks. */
export type TaskWithSubtasks = TaskRead & { subtasks: TaskRead[] };

/** A Task shown outside its List (Priority View, Agenda): a Subtask names its parent. */
export type TaskInView = TaskRead & { parentTitle: string | null };

/** How the viewer sees dates and Titles: their zone, and their Language's locale for sorting. */
export interface ReadOptions {
	timeZone: string;
	locale?: string;
}

/** Serializes the User's Tasks with their short ids. */
function withShortIds(scope: UserScope): (task: Task) => TaskRead {
	const short = taskShortIds(scope);
	return (task) => ({ ...serializeTask(task), shortId: short.get(task.id) as string });
}

export interface ListTasksRead {
	list: SerializedList & { shortId: string };
	/**
	 * The open top-level Tasks in the List's Sort Mode, each with its Subtasks: the open ones in the
	 * Sort Mode, then the Completed ones in Custom Order.
	 */
	tasks: TaskWithSubtasks[];
	/** With `completed`: the Completed top-level Tasks, most recently Completed first. */
	completed?: TaskWithSubtasks[];
}

/** A List's Tasks (`GET /api/lists/[ref]/tasks`), or `undefined` if it isn't the User's. */
export function readListTasks(
	scope: UserScope,
	listId: string,
	options: ReadOptions & { completed: boolean }
): ListTasksRead | undefined {
	const list = getList(scope, listId);
	if (!list) return undefined;
	const read = withShortIds(scope);
	const all = getListTasks(scope, listId).map(read);
	const sort = (tasks: TaskRead[]) =>
		sortTasks(tasks, list.sortMode, options.timeZone, options.locale);
	const withSubtasks = (task: TaskRead): TaskWithSubtasks => {
		const subtasks = subtasksOf(all, task.id);
		return {
			...task,
			subtasks: [
				...sort(subtasks.filter((subtask) => !subtask.completedAt)),
				...subtasks.filter((subtask) => subtask.completedAt)
			]
		};
	};
	return {
		list: { ...serializeList(list), shortId: listShortIds(scope).get(list.id) as string },
		tasks: sort(openTasksOf(all, listId)).map(withSubtasks),
		...(options.completed && { completed: completedTasksOf(all, listId).map(withSubtasks) })
	};
}

/** One Task with its Subtasks (`GET /api/tasks/[ref]`), or `undefined` if it isn't the User's. */
export function readTask(
	scope: UserScope,
	id: string
): { task: TaskWithSubtasks & { parentTitle: string | null } } | undefined {
	const task = getTask(scope, id);
	if (!task) return undefined;
	const read = withShortIds(scope);
	const parent = task.parentId === null ? undefined : getTask(scope, task.parentId);
	const subtasks = task.parentId === null ? subtasksOf(getListTasks(scope, task.listId), id) : [];
	return {
		task: {
			...read(task),
			parentTitle: parent?.title ?? null,
			subtasks: subtasks.map(read)
		}
	};
}

function inView(read: (task: Task) => TaskRead, byId: Map<string, Task>) {
	return (task: Task): TaskInView => ({
		...read(task),
		parentTitle: task.parentId === null ? null : (byId.get(task.parentId)?.title ?? null)
	});
}

/** The Priority View (`GET /api/priority`): its groups High, Medium and Low, empty ones too. */
export function readPriorityView(
	scope: UserScope,
	options: ReadOptions
): { groups: { priority: Priority; tasks: TaskInView[] }[] } {
	const { tasks, related } = getPriorityViewTasks(scope);
	const byId = new Map([...tasks, ...related].map((task) => [task.id, task]));
	const show = inView(withShortIds(scope), byId);
	const serialized = new Map(tasks.map((task) => [task.id, serializeTask(task)]));
	return {
		groups: PRIORITIES.map((priority) => ({
			priority,
			tasks: priorityGroup(serialized.values(), priority, options.timeZone, options.locale).map(
				(task) => show(byId.get(task.id) as Task)
			)
		}))
	};
}

export interface AgendaRead {
	/** The range shown, as `YYYY-MM-DD`, both inclusive. */
	from: string;
	to: string;
	overdue: TaskInView[];
	days: { date: string; tasks: TaskInView[] }[];
}

/** The Agenda (`GET /api/agenda`) over `range`, for a viewer at `now`. */
export function readAgenda(scope: UserScope, range: AgendaRange, viewer: Viewer): AgendaRead {
	const open = getOpenTasks(scope);
	const byId = new Map(open.map((task) => [task.id, task]));
	const show = inView(withShortIds(scope), byId);
	const serialized = open.map(serializeTask);
	const { overdue, days } = agenda(serialized, range, viewer);
	const shown = (task: SerializedTask) => show(byId.get(task.id) as Task);
	return {
		from: range.from.toString(),
		to: range.to.toString(),
		overdue: overdue.map(shown),
		days: days.map((day) => ({ date: day.date.toString(), tasks: day.tasks.map(shown) }))
	};
}
