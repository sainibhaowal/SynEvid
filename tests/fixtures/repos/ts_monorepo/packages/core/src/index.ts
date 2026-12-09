// Core package - shared utilities

export interface User {
  id: string;
  name: string;
  email: string;
}

export interface ApiResponse<T> {
  data: T;
  error?: string;
}

export function validateUser(user: unknown): user is User {
  return (
    typeof user === 'object' &&
    user !== null &&
    'id' in user &&
    'name' in user &&
    'email' in user
  );
}

export function formatUser(user: User): string {
  return `${user.name} (${user.email})`;
}

export function createUser(id: string, name: string, email: string): User {
  return { id, name, email };
}