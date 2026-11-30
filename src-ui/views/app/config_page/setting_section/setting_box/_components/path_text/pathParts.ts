// A path cut into the parts a line may break between (#1535): each part ends with its separators,
// "\" or "/" (a run of them, such as the two of a network path, stays together), and the last
// part is the name after them. The parts joined are the path, unchanged. One pass over the path,
// without a regular expression, so a long name costs no more than its length.
const isSeparator = (character: string | undefined): boolean => character === "\\" || character === "/";

export const pathParts = (path: string): string[] => {
    const parts: string[] = [];
    let start = 0;
    for (let index = 0; index < path.length; index++) {
        // A part ends after the last separator of a run.
        if (isSeparator(path[index]) && !isSeparator(path[index + 1])) {
            parts.push(path.slice(start, index + 1));
            start = index + 1;
        }
    }
    if (start < path.length) parts.push(path.slice(start));
    return parts;
};
