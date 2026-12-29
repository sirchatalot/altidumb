/** The last part of a path, on any system. */
export const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** What comes before the name, with the mark after it. */
export const folderOf = (path: string) => path.slice(0, path.length - fileName(path).length);
