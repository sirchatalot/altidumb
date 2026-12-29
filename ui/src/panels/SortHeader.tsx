import { clicked, type Sorting } from "../sorting";

interface Props {
  column: string;
  sorting: Sorting;
  sort: (sorting: Sorting) => void;
}

/** The header of a column, which sorts the table when it is clicked. */
export function SortHeader({ column, sorting, sort }: Props) {
  const isOn = sorting.column === column;
  const order = !isOn ? "none" : sorting.down ? "descending" : "ascending";
  return (
    <th aria-sort={order}>
      <button type="button" className="sort" onClick={() => sort(clicked(sorting, column))}>
        {column}
        <span>{isOn && (sorting.down ? "\u25be" : "\u25b4")}</span>
      </button>
    </th>
  );
}
