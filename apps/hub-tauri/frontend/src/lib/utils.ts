import { type ClassValue, clsx } from 'clsx';
import { twMerge } from 'tailwind-merge';

export function cn(...inputs: ClassValue[]) {
	return twMerge(clsx(inputs));
}

export function truncatePath(path: string, maxLen: number): string {
	if (path.length <= maxLen) return path;
	return '...' + path.slice(-maxLen + 3);
}
