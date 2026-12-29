/** The last part of a path, on any system. */
export const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;
