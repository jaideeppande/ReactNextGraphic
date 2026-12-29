import { Action, Task } from './types';

export const initialTasks: Task[] = [
  { id: 1, title: 'Compile TSX to native code', priority: 'high', done: true },
  { id: 2, title: 'Lay out with Yoga', priority: 'medium', done: true },
  { id: 3, title: 'Draw every pixel on the GPU', priority: 'high', done: false, note: 'One shader, one draw call per screen' },
  { id: 4, title: 'Run animations without re-rendering', priority: 'medium', done: false },
  { id: 5, title: 'Fling this list', priority: 'low', done: false, note: 'Scrolling never calls component code' },
  { id: 6, title: 'Ship without a JavaScript engine', priority: 'high', done: false },
  { id: 7, title: 'Hold a row to delete it', priority: 'low', done: false },
  { id: 8, title: 'Add a task with the button below', priority: 'low', done: false },
];

export function reducer(tasks: Task[], action: Action): Task[] {
  switch (action.type) {
    case 'add': {
      const id = tasks.reduce((max, t) => Math.max(max, t.id), 0) + 1;
      return [...tasks, { id, title: action.title!, priority: action.priority!, done: false }];
    }
    case 'toggle':
      return tasks.map(t => (t.id === action.id ? { ...t, done: !t.done } : t));
    case 'remove':
      return tasks.filter(t => t.id !== action.id);
    case 'clear':
      return tasks.filter(t => !t.done);
    default:
      return tasks;
  }
}
