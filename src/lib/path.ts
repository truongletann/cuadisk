export type PathStyle = "windows" | "posix";

const WINDOWS_DRIVE_PREFIX_RE = /^[a-zA-Z]:/;
const WINDOWS_DRIVE_ROOT_RE = /^[a-zA-Z]:[\\/]?$/;
const UNC_ROOT_RE = /^\\\\[^\\/]+[\\/][^\\/]+[\\/]?$/;

/**
 * Infers whether a path uses Windows (`\`, `C:\`, `\\server\share`) or POSIX (`/`) conventions.
 */
export function detectPathStyle(path: string): PathStyle {
  const trimmed = path.trim();
  if (trimmed.startsWith("/")) {
    return "posix";
  }
  if (trimmed.startsWith("\\\\") || WINDOWS_DRIVE_PREFIX_RE.test(trimmed)) {
    return "windows";
  }
  if (trimmed.includes("\\") && !trimmed.includes("/")) {
    return "windows";
  }
  if (trimmed.includes("/") && !trimmed.includes("\\")) {
    return "posix";
  }
  return "windows";
}

/**
 * Produces a lowercase, separator-normalized comparison key without coercing POSIX
 * paths into backslashes or stripping the POSIX root `"/"`.
 */
export function normalizePathKey(path: string): string {
  const trimmed = path.trim();
  if (!trimmed) {
    return "";
  }
  if (detectPathStyle(trimmed) === "posix") {
    const collapsed = trimmed.replace(/\/+/g, "/");
    if (collapsed === "/") {
      return "/";
    }
    return collapsed.replace(/\/+$/, "").toLowerCase();
  }
  return trimmed.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
}

/**
 * Joins a base directory path and a child segment using the base path's separator style.
 * Guarantees joining `"/"` + `"Users"` returns `"/Users"` (never `"//Users"`).
 */
export function joinPath(base: string, child: string): string {
  const trimmedBase = base.trim();
  const trimmedChild = child.trim();
  if (!trimmedBase) {
    return trimmedChild;
  }
  if (!trimmedChild) {
    return trimmedBase;
  }

  if (detectPathStyle(trimmedBase) === "posix") {
    const cleanBase = trimmedBase.replace(/\/+$/, "");
    const cleanChild = trimmedChild.replace(/^\/+/, "");
    if (!cleanChild) {
      return cleanBase || "/";
    }
    return cleanBase ? `${cleanBase}/${cleanChild}` : `/${cleanChild}`;
  }

  const cleanBase = trimmedBase.replace(/[\\/]+$/, "");
  const cleanChild = trimmedChild.replace(/^[\\/]+/, "").replace(/\//g, "\\");
  if (!cleanChild) {
    return /^[a-zA-Z]:$/.test(cleanBase) ? `${cleanBase}\\` : cleanBase;
  }
  return `${cleanBase}\\${cleanChild}`;
}

/**
 * Returns whether the path represents a filesystem root (`"/"`, `"C:\\"`, `"C:"`, or UNC share root).
 */
export function isRootPath(path: string): boolean {
  const trimmed = path.trim();
  if (!trimmed) {
    return false;
  }
  if (detectPathStyle(trimmed) === "posix") {
    return /^\/+$/.test(trimmed);
  }
  return WINDOWS_DRIVE_ROOT_RE.test(trimmed) || UNC_ROOT_RE.test(trimmed);
}

/**
 * Returns the parent directory path while keeping roots stable (`parentPath("/") === "/"`).
 */
export function parentPath(path: string): string {
  const trimmed = path.trim();
  if (!trimmed) {
    return "";
  }
  if (detectPathStyle(trimmed) === "posix") {
    const collapsed = trimmed.replace(/\/+/g, "/");
    if (collapsed === "/") {
      return "/";
    }
    const noTrail = collapsed.replace(/\/+$/, "");
    const sep = noTrail.lastIndexOf("/");
    if (sep <= 0) {
      return "/";
    }
    return noTrail.slice(0, sep);
  }

  const normalized = trimmed.replace(/\//g, "\\");
  if (/^[a-zA-Z]:\\?$/.test(normalized)) {
    return `${normalized[0].toUpperCase()}:\\`;
  }
  const noTrail = normalized.replace(/\\+$/, "");
  const sep = noTrail.lastIndexOf("\\");
  if (sep < 0) {
    return noTrail;
  }
  if (sep === 2 && WINDOWS_DRIVE_PREFIX_RE.test(noTrail)) {
    return `${noTrail.slice(0, 2)}\\`;
  }
  if (noTrail.startsWith("\\\\")) {
    const parts = noTrail.slice(2).split("\\").filter(Boolean);
    if (parts.length <= 2) {
      return noTrail;
    }
  }
  return noTrail.slice(0, sep);
}

/**
 * Returns the final display segment of a path, preserving roots (`"/"`, `"C:\\"`).
 */
export function basename(path: string): string {
  const trimmed = path.trim();
  if (!trimmed) {
    return "";
  }
  if (detectPathStyle(trimmed) === "posix") {
    const collapsed = trimmed.replace(/\/+/g, "/");
    if (collapsed === "/") {
      return "/";
    }
    const noTrail = collapsed.replace(/\/+$/, "");
    const sep = noTrail.lastIndexOf("/");
    return sep >= 0 && sep + 1 < noTrail.length ? noTrail.slice(sep + 1) : noTrail;
  }

  const normalized = trimmed.replace(/\//g, "\\");
  if (/^[a-zA-Z]:\\?$/.test(normalized)) {
    return `${normalized[0].toUpperCase()}:\\`;
  }
  const noTrail = normalized.replace(/\\+$/, "");
  const sep = noTrail.lastIndexOf("\\");
  return sep >= 0 && sep + 1 < noTrail.length ? noTrail.slice(sep + 1) : noTrail;
}

/**
 * Returns true if `childKey` is strictly nested inside `ancestorKey`.
 */
export function isDescendantPath(ancestorKey: string, childKey: string): boolean {
  const anc = normalizePathKey(ancestorKey);
  const child = normalizePathKey(childKey);
  if (!anc || !child || anc === child) {
    return false;
  }
  if (detectPathStyle(anc) === "posix") {
    if (anc === "/") {
      return child.startsWith("/") && child.length > 1;
    }
    return child.startsWith(`${anc}/`);
  }
  return child.startsWith(`${anc}\\`);
}
