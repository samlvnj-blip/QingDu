export function groups(pages, { coverSingle = true } = {}) {
  const out = []; let i = 0;
  const wide = (page) => Number(page.width) > 0 && Number(page.height) > 0 && Number(page.width) > Number(page.height);
  if (coverSingle && pages.length) { out.push({ start: 0, end: 0 }); i = 1; }
  while (i < pages.length) {
    const p = pages[i];
    if (wide(p)) { out.push({ start: i, end: i }); i++; continue; }
    if (i + 1 < pages.length && !wide(pages[i + 1])) { out.push({ start: i, end: i + 1 }); i += 2; }
    else { out.push({ start: i, end: i }); i++; }
  }
  return out;
}
export function groupOf(gs, pageIndex) { return gs.findIndex(g => pageIndex >= g.start && pageIndex <= g.end); }
