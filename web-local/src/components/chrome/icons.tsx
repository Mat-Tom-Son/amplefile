import type { CSSProperties } from "react";
import {
  Warning16Regular, Warning20Regular,
  AddCircle16Regular, AddCircle20Regular,
  Archive16Regular, Archive20Regular,
  ArrowClockwise16Regular, ArrowClockwise20Regular,
  ArrowDown16Regular, ArrowDown20Regular,
  ArrowUndo16Regular, ArrowUndo20Regular,
  ArrowUp16Regular, ArrowUp20Regular,
  Checkmark16Regular, Checkmark20Regular,
  ChevronDown16Regular, ChevronDown20Regular,
  ChevronLeft16Regular, ChevronLeft20Regular,
  ChevronRight16Regular, ChevronRight20Regular,
  Circle16Regular, Circle20Regular,
  Clock16Regular, Clock20Regular,
  Compose16Regular, Compose20Regular,
  Dismiss16Regular, Dismiss20Regular,
  Document16Regular, Document20Regular,
  Folder16Regular, Folder20Regular,
  History16Regular, History20Regular,
  Link16Regular, Link20Regular,
  MoreHorizontal16Regular, MoreHorizontal20Regular,
  Search16Regular, Search20Regular,
  SpinnerIos16Regular, SpinnerIos20Regular,
  Square16Regular, Square20Regular,
  type FluentIcon,
} from "@fluentui/react-icons";

/**
 * Interface icons are drawn from Fluent, the family menus and Settings use
 * (docs/visual-design.md). These components keep the names and `size` prop the
 * call sites were written with, so a call site reads the same while its
 * drawing matches the rest of the app. A size of 16 or less uses Fluent's
 * 16px drawing, which has the right stroke weight at small sizes.
 */
interface IconProps {
  size?: number;
  className?: string;
  style?: CSSProperties;
  title?: string;
  "aria-hidden"?: boolean | "true" | "false";
  "aria-label"?: string;
}

function icon(name: string, small: FluentIcon, large: FluentIcon = small) {
  function Icon({ size = 16, style, ...rest }: IconProps) {
    const Drawing = size <= 16 ? small : large;
    return <Drawing {...rest} style={{ width: size, height: size, flex: "0 0 auto", ...style }} />;
  }
  Icon.displayName = name;
  return Icon;
}

export const AlertTriangle = icon("AlertTriangle", Warning16Regular, Warning20Regular);
export const Archive = icon("Archive", Archive16Regular, Archive20Regular);
export const ArrowDown = icon("ArrowDown", ArrowDown16Regular, ArrowDown20Regular);
export const ArrowUp = icon("ArrowUp", ArrowUp16Regular, ArrowUp20Regular);
export const Check = icon("Check", Checkmark16Regular, Checkmark20Regular);
export const ChevronDown = icon("ChevronDown", ChevronDown16Regular, ChevronDown20Regular);
export const ChevronLeft = icon("ChevronLeft", ChevronLeft16Regular, ChevronLeft20Regular);
export const ChevronRight = icon("ChevronRight", ChevronRight16Regular, ChevronRight20Regular);
export const Circle = icon("Circle", Circle16Regular, Circle20Regular);
export const CirclePlus = icon("CirclePlus", AddCircle16Regular, AddCircle20Regular);
export const Clock3 = icon("Clock3", Clock16Regular, Clock20Regular);
export const File = icon("File", Document16Regular, Document20Regular);
export const Folder = icon("Folder", Folder16Regular, Folder20Regular);
export const History = icon("History", History16Regular, History20Regular);
export const Link2 = icon("Link2", Link16Regular, Link20Regular);
export const Loader2 = icon("Loader2", SpinnerIos16Regular, SpinnerIos20Regular);
export const MoreHorizontal = icon("MoreHorizontal", MoreHorizontal16Regular, MoreHorizontal20Regular);
export const RefreshCw = icon("RefreshCw", ArrowClockwise16Regular, ArrowClockwise20Regular);
export const Search = icon("Search", Search16Regular, Search20Regular);
export const Square = icon("Square", Square16Regular, Square20Regular);
export const SquarePen = icon("SquarePen", Compose16Regular, Compose20Regular);
export const Undo2 = icon("Undo2", ArrowUndo16Regular, ArrowUndo20Regular);
export const X = icon("X", Dismiss16Regular, Dismiss20Regular);
