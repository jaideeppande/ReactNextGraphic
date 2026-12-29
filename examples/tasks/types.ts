export type Priority = 'low' | 'medium' | 'high';

export type Task = {
  id: number;
  title: string;
  priority: Priority;
  done: boolean;
  note?: string;
};

export type Filter = 'All' | 'Active' | 'Done';

export type Action =
  | { type: 'add'; title: string; priority: Priority }
  | { type: 'toggle'; id: number }
  | { type: 'remove'; id: number }
  | { type: 'clear' };
