import type { FilterSpec } from "../types/api";

export type SizeUnitOption = "kb" | "mb" | "gb";
export type NodeKindFilter = "all" | "files" | "folders";

const UNIT_MULTIPLIERS: Record<SizeUnitOption, number> = {
  kb: 1024,
  mb: 1024 * 1024,
  gb: 1024 * 1024 * 1024,
};

export function parseGlobTokens(input: string): {
  includeGlobs: string[];
  excludeGlobs: string[];
} {
  const includeGlobs: string[] = [];
  const excludeGlobs: string[] = [];
  for (const raw of input.split(/[;\s]+/)) {
    const token = raw.trim();
    if (!token) continue;
    if (token.startsWith("-")) {
      const rest = token.slice(1).trim();
      if (rest) {
        excludeGlobs.push(rest);
      }
    } else {
      includeGlobs.push(token);
    }
  }
  return { includeGlobs, excludeGlobs };
}

export function parseByteSize(valueText: string, unit: SizeUnitOption): number | null {
  const trimmed = valueText.trim();
  if (!trimmed) return null;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed) || parsed < 0) return null;
  return Math.round(parsed * UNIT_MULTIPLIERS[unit]);
}

export function buildToolbarFilterSpec(params: {
  text: string;
  regex?: string;
  minSizeText?: string;
  minSizeUnit?: SizeUnitOption;
  kindFilter?: NodeKindFilter;
}): FilterSpec {
  const { includeGlobs, excludeGlobs } = parseGlobTokens(params.text);
  const regex = params.regex?.trim() ? params.regex.trim() : null;
  const minSize = params.minSizeText
    ? parseByteSize(params.minSizeText, params.minSizeUnit ?? "mb")
    : null;
  const kind = params.kindFilter ?? "all";

  return {
    includeGlobs,
    excludeGlobs,
    regex,
    minSize,
    filesOnly: kind === "files",
    foldersOnly: kind === "folders",
  };
}

export function isFilterSpecEmpty(spec: FilterSpec): boolean {
  return (
    (!spec.includeGlobs || spec.includeGlobs.length === 0) &&
    (!spec.excludeGlobs || spec.excludeGlobs.length === 0) &&
    !spec.regex &&
    spec.minSize == null &&
    spec.maxSize == null &&
    spec.minDateSecs == null &&
    spec.maxDateSecs == null &&
    !spec.requiredFlags &&
    !spec.excludedFlags &&
    !spec.filesOnly &&
    !spec.foldersOnly
  );
}
