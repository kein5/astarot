// A path cut into the parts a line may break between (#1535): each part ends with its separators,
// "\" or "/" (a run of them, such as the two of a network path, stays together), and the last
// part is the name after them. The parts joined are the path, unchanged.
export const pathParts = (path: string): string[] => path.match(/[^\\/]*[\\/]+|[^\\/]+$/g) ?? [];
