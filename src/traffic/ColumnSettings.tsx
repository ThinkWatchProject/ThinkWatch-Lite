import { Label } from "@/ui/label";
import type { Dispatch, SetStateAction } from "react";
import { ArrowDownIcon, ArrowUpIcon, Columns3Icon } from "lucide-react";
import { useText } from "@/i18n";
import { Button } from "@/ui/button";
import { Checkbox } from "@/ui/checkbox";
import { OPENABLE_ROW } from "@/ui/openable";
import { SelectField, SelectOption } from "@/ui/select-field";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/ui/popover";
import { cn } from "@/lib/utils";
import { sortRow, useReorder } from "@/routing/useReorder";
import { COMPACT_COLUMNS, DEFAULT_COLUMNS, moveColumn, orderedColumns, pinColumn, reorderColumn, toggleColumn, type Columns, type Pin } from "./columns";
import { trafficText } from "./Traffic.i18n";
import type { Col } from "./virtual";

interface ColumnSettingsProps {
  settings: Columns;
  columns: Col[];
  onChange: Dispatch<SetStateAction<Columns>>;
}

export function ColumnSettings(props: ColumnSettingsProps) {
  const t = useText(trafficText);
  const { settings, onChange } = props;
  const order = orderedColumns(settings);
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="outline" size="sm">
          <Columns3Icon />
          {t.columns}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="max-h-(--radix-popover-content-available-height) w-80 max-w-[calc(100vw-2rem)]">
        <PopoverTitle>{t.columns}</PopoverTitle>
        <div className="flex gap-1">
          <Button variant="outline" size="xs" onClick={() => onChange(COMPACT_COLUMNS)}>
            {t.compactColumns}
          </Button>
          <Button variant="ghost" size="xs" onClick={() => onChange(DEFAULT_COLUMNS)}>
            {t.resetColumns}
          </Button>
        </div>
        <div className="min-h-0 overflow-y-auto">
          <ColumnGroup {...props} rows={["status"]} />
          {(["left", "none", "right"] as const).map((pin) => (
            <ColumnGroup
              key={pin}
              {...props}
              rows={order.filter((col) => col !== "status" && (settings.pinned[col] ?? "none") === pin)}
            />
          ))}
        </div>
      </PopoverContent>
    </Popover>
  );
}

function ColumnGroup({ settings, columns, onChange, rows }: ColumnSettingsProps & { rows: Col[] }) {
  const t = useText(trafficText);
  const reorder = useReorder((from, to) => {
    const col = rows[from];
    if (col) onChange((prev) => reorderColumn(prev, col, rows[to]));
  }, { bounded: true });
  if (rows.length === 0) return null;
  return (
    <div>
      {rows.map((col, i) => (
        <div
          key={col}
          {...reorder.row(i, rows.length)}
          className={cn("flex items-center gap-2 py-1", OPENABLE_ROW, sortRow(reorder.state(i, rows.length)))}
        >
          <Label className="flex min-w-0 flex-1 items-center gap-2">
            <Checkbox
              checked={columns.includes(col)}
              disabled={col === "status"}
              onCheckedChange={(shown) => onChange((prev) => toggleColumn(prev, col, shown === true))}
            />
            {t[col]}
          </Label>
          <SelectField size="inline" className="w-24 shrink-0"
            aria-label={t.pinColumn(t[col])}
            value={settings.pinned[col] ?? "none"}
            onValueChange={(nextValue) => onChange((prev) => pinColumn(prev, col, nextValue === "none" ? null : nextValue as Pin))}
          >
            <SelectOption value="none" disabled={col === "status" && Object.entries(settings.pinned).some(([c, p]) => c !== "status" && p === "left")}>{t.unpinnedColumn}</SelectOption>
            <SelectOption value="left">{t.pinColumnLeft}</SelectOption>
            {col !== "status" && <SelectOption value="right">{t.pinColumnRight}</SelectOption>}
          </SelectField>
          <Button
            variant="ghost"
            size="icon-xs"
            disabled={moveColumn(settings, col, -1) === settings}
            aria-label={t.moveColumnUp(t[col])}
            onClick={() => onChange((prev) => moveColumn(prev, col, -1))}
          ><ArrowUpIcon /></Button>
          <Button
            variant="ghost"
            size="icon-xs"
            disabled={moveColumn(settings, col, 1) === settings}
            aria-label={t.moveColumnDown(t[col])}
            onClick={() => onChange((prev) => moveColumn(prev, col, 1))}
          ><ArrowDownIcon /></Button>
        </div>
      ))}
    </div>
  );
}
