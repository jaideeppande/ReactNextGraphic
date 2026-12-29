import { Priority } from './types';

export const colors = {
  background: '#0f1115',
  card: '#1a1d24',
  cardPressed: '#22262f',
  border: '#2a2f3a',
  text: '#f2f4f8',
  muted: '#8a93a6',
  accent: '#6d8bff',
};

export function priorityColor(p: Priority): string {
  switch (p) {
    case 'high':
      return '#ff6b6b';
    case 'medium':
      return '#ffb454';
    default:
      return '#4fd1a5';
  }
}
