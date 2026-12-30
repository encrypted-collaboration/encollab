// encollab E2EE Spreadsheet Engine (CSP-safe parser, 45+ formulas, autocomplete,
// resizable columns, row/column context menu with formula ref shifting, undo/redo, formatting, CSV)

const SHEET_FUNCTIONS = [
  { name: 'SUM', sig: 'SUM(range_or_vals...)', desc: 'Sum of numbers and ranges' },
  { name: 'AVERAGE', sig: 'AVERAGE(range_or_vals...)', desc: 'Arithmetic mean of numbers' },
  { name: 'AVG', sig: 'AVG(range_or_vals...)', desc: 'Alias for AVERAGE' },
  { name: 'MIN', sig: 'MIN(range_or_vals...)', desc: 'Smallest numeric value' },
  { name: 'MAX', sig: 'MAX(range_or_vals...)', desc: 'Largest numeric value' },
  { name: 'MEDIAN', sig: 'MEDIAN(range_or_vals...)', desc: 'Median of numeric values' },
  { name: 'COUNT', sig: 'COUNT(range_or_vals...)', desc: 'Count of numeric values' },
  { name: 'COUNTA', sig: 'COUNTA(range_or_vals...)', desc: 'Count of non-empty cells' },
  { name: 'COUNTBLANK', sig: 'COUNTBLANK(range)', desc: 'Count of empty cells in range' },
  { name: 'COUNTIF', sig: 'COUNTIF(range, criteria)', desc: 'Count cells matching criteria (e.g. ">10")' },
  { name: 'SUMIF', sig: 'SUMIF(range, criteria, [sum_range])', desc: 'Sum cells matching criteria' },
  { name: 'AVERAGEIF', sig: 'AVERAGEIF(range, criteria, [avg_range])', desc: 'Average cells matching criteria' },
  { name: 'PRODUCT', sig: 'PRODUCT(range_or_vals...)', desc: 'Multiply all values together' },
  { name: 'STDEV', sig: 'STDEV(range_or_vals...)', desc: 'Sample standard deviation' },
  { name: 'VAR', sig: 'VAR(range_or_vals...)', desc: 'Sample variance' },
  { name: 'IF', sig: 'IF(condition, true_val, false_val)', desc: 'Conditional branch' },
  { name: 'IFS', sig: 'IFS(cond1, val1, cond2, val2, ...)', desc: 'First matching condition' },
  { name: 'IFERROR', sig: 'IFERROR(value, fallback)', desc: 'Return fallback if value errors' },
  { name: 'AND', sig: 'AND(cond1, cond2, ...)', desc: 'True if all arguments are truthy' },
  { name: 'OR', sig: 'OR(cond1, cond2, ...)', desc: 'True if any argument is truthy' },
  { name: 'NOT', sig: 'NOT(cond)', desc: 'Logical negation' },
  { name: 'XOR', sig: 'XOR(cond1, cond2, ...)', desc: 'Logical exclusive OR' },
  { name: 'ISBLANK', sig: 'ISBLANK(cell)', desc: 'True if cell is empty' },
  { name: 'ISNUMBER', sig: 'ISNUMBER(val)', desc: 'True if value is a number' },
  { name: 'ABS', sig: 'ABS(number)', desc: 'Absolute value' },
  { name: 'ROUND', sig: 'ROUND(number, [digits])', desc: 'Round to nearest decimal places' },
  { name: 'ROUNDUP', sig: 'ROUNDUP(number, [digits])', desc: 'Round away from zero' },
  { name: 'ROUNDDOWN', sig: 'ROUNDDOWN(number, [digits])', desc: 'Round toward zero' },
  { name: 'FLOOR', sig: 'FLOOR(number, [significance])', desc: 'Round down to multiple' },
  { name: 'CEIL', sig: 'CEIL(number, [significance])', desc: 'Round up to multiple' },
  { name: 'INT', sig: 'INT(number)', desc: 'Round down to nearest integer' },
  { name: 'MOD', sig: 'MOD(dividend, divisor)', desc: 'Remainder after division' },
  { name: 'POWER', sig: 'POWER(base, exponent)', desc: 'Raise base to exponent' },
  { name: 'SQRT', sig: 'SQRT(number)', desc: 'Square root' },
  { name: 'SIGN', sig: 'SIGN(number)', desc: 'Returns -1, 0, or 1' },
  { name: 'PI', sig: 'PI()', desc: 'Value of pi (3.14159...)' },
  { name: 'RAND', sig: 'RAND()', desc: 'Random number in [0, 1)' },
  { name: 'CONCAT', sig: 'CONCAT(val1, val2, ...)', desc: 'Join text and ranges' },
  { name: 'TEXTJOIN', sig: 'TEXTJOIN(delim, ignore_empty, vals...)', desc: 'Join text with delimiter' },
  { name: 'LEN', sig: 'LEN(text)', desc: 'Length of text string' },
  { name: 'LOWER', sig: 'LOWER(text)', desc: 'Convert text to lowercase' },
  { name: 'UPPER', sig: 'UPPER(text)', desc: 'Convert text to uppercase' },
  { name: 'TRIM', sig: 'TRIM(text)', desc: 'Remove leading/trailing whitespace' },
  { name: 'LEFT', sig: 'LEFT(text, [num_chars])', desc: 'First N characters' },
  { name: 'RIGHT', sig: 'RIGHT(text, [num_chars])', desc: 'Last N characters' },
  { name: 'MID', sig: 'MID(text, start_1based, length)', desc: 'Substring from start' },
  { name: 'SUBSTITUTE', sig: 'SUBSTITUTE(text, old, new)', desc: 'Replace text occurrences' },
  { name: 'FIND', sig: 'FIND(needle, haystack)', desc: 'Case-sensitive 1-based position' },
  { name: 'VLOOKUP', sig: 'VLOOKUP(key, range, col_idx, [exact])', desc: 'Vertical lookup in leftmost column' },
  { name: 'HLOOKUP', sig: 'HLOOKUP(key, range, row_idx, [exact])', desc: 'Horizontal lookup in top row' },
  { name: 'INDEX', sig: 'INDEX(range, row, [col])', desc: 'Value at 1-based row/col in range' },
  { name: 'MATCH', sig: 'MATCH(key, range, [match_type])', desc: '1-based position in 1D range' },
  { name: 'TODAY', sig: 'TODAY()', desc: 'Current local date (YYYY-MM-DD)' },
  { name: 'NOW', sig: 'NOW()', desc: 'Current local date & time' },
  { name: 'DATE', sig: 'DATE(year, month, day)', desc: 'Format ISO date string' },
  { name: 'YEAR', sig: 'YEAR(date_str)', desc: 'Extract year from date' },
  { name: 'MONTH', sig: 'MONTH(date_str)', desc: 'Extract 1-12 month from date' },
  { name: 'DAY', sig: 'DAY(date_str)', desc: 'Extract 1-31 day from date' },
  { name: 'PMT', sig: 'PMT(rate, nper, pv, [fv], [type])', desc: 'Periodic payment for a loan or annuity' },
  { name: 'IPMT', sig: 'IPMT(rate, per, nper, pv, [fv], [type])', desc: 'Interest payment for a given period' },
  { name: 'PPMT', sig: 'PPMT(rate, per, nper, pv, [fv], [type])', desc: 'Principal payment for a given period' },
  { name: 'PV', sig: 'PV(rate, nper, pmt, [fv], [type])', desc: 'Present value of an investment or loan' },
  { name: 'FV', sig: 'FV(rate, nper, pmt, [pv], [type])', desc: 'Future value of an investment or loan' },
  { name: 'NPER', sig: 'NPER(rate, pmt, pv, [fv], [type])', desc: 'Number of periods for an investment or loan' },
  { name: 'RATE', sig: 'RATE(nper, pmt, pv, [fv], [type], [guess])', desc: 'Interest rate per period' },
  { name: 'CUMIPMT', sig: 'CUMIPMT(rate, nper, pv, start, end, type)', desc: 'Cumulative interest paid between periods' },
  { name: 'CUMPRINC', sig: 'CUMPRINC(rate, nper, pv, start, end, type)', desc: 'Cumulative principal paid between periods' },
  { name: 'EFFECT', sig: 'EFFECT(nominal_rate, npery)', desc: 'Effective annual interest rate' },
  { name: 'NOMINAL', sig: 'NOMINAL(effect_rate, npery)', desc: 'Nominal annual interest rate' },
  { name: 'NPV', sig: 'NPV(rate, val1, [val2], ...)', desc: 'Net present value of periodic cash flows' },
  { name: 'IRR', sig: 'IRR(values_range, [guess])', desc: 'Internal rate of return for cash flows' },
];

function colIndexToLabel(idx) {
  let n = idx + 1, s = '';
  while (n > 0) {
    const rem = (n - 1) % 26;
    s = String.fromCharCode(65 + rem) + s;
    n = Math.floor((n - 1) / 26);
  }
  return s;
}

function colLabelToIndex(lbl) {
  let res = 0;
  const u = lbl.toUpperCase();
  for (let i = 0; i < u.length; i++) res = res * 26 + (u.charCodeAt(i) - 64);
  return res - 1;
}

function parseCellRef(str) {
  const m = str.match(/^\$?([A-Z]{1,3})\$?(\d+)$/i);
  if (!m) return null;
  return { c: colLabelToIndex(m[1]), r: parseInt(m[2], 10) - 1, absC: str.startsWith('$'), absR: str.includes('$', 1) };
}

function cellCoord(r, c) { return `${colIndexToLabel(c)}${r + 1}`; }

function loadSheetPayload(rawStr) {
  const empty = () => ({
    grid: Array.from({ length: 16 }, () => Array(8).fill('')),
    colWidths: {},
    styles: {},
    charts: [],
    freezeHeader: false,
  });
  try {
    const parsed = JSON.parse(rawStr);
    if (Array.isArray(parsed)) return { ...empty(), grid: parsed.length ? parsed : empty().grid };
    if (parsed && Array.isArray(parsed.grid)) {
      return {
        grid: parsed.grid.length ? parsed.grid : empty().grid,
        colWidths: parsed.colWidths || {},
        styles: parsed.styles || {},
        charts: Array.isArray(parsed.charts) ? parsed.charts : [],
        freezeHeader: !!parsed.freezeHeader,
      };
    }
  } catch (_) {}
  return empty();
}

function readWorkbook(raw) {
  let book;
  try { book = JSON.parse(raw); } catch {}
  if (!Array.isArray(book?.sheets) || !book.sheets.length)
    return [{name:'Sheet1', ...loadSheetPayload(raw)}];
  return book.sheets.map((tab,i) => ({
    name:String(tab.name || 'Sheet'+(i+1)), ...loadSheetPayload(JSON.stringify(tab))
  }));
}

function syncActiveTab() {
  const m = state.sheetMeta;
  m.index ??= 0;
  m.sheets ??= [{name:'Sheet1'}];
  Object.assign(m.sheets[m.index], {grid:state.sheetData, colWidths:m.colWidths,
    styles:m.styles, charts:m.charts, freezeHeader:m.freezeHeader});
  return m.sheets;
}

function activateTab(index) {
  const m = state.sheetMeta, tab = m.sheets[index];
  m.index = index;
  state.sheetData = tab.grid;
  Object.assign(m, {styles:tab.styles, charts:tab.charts, colWidths:tab.colWidths,
    freezeHeader:tab.freezeHeader, active:{r:0,c:0}, dragMode:null,
    selection:{r1:0,c1:0,r2:0,c2:0,mode:'cell'}});
}

function serializeSheetPayload(history = false) {
  return JSON.stringify({sheets:syncActiveTab(), index:history ? state.sheetMeta.index : undefined});
}

function restoreWorkbook(raw) {
  state.sheetMeta.sheets = readWorkbook(raw);
  activateTab(JSON.parse(raw).index || 0);
}

function switchSheet(index) {
  syncActiveTab();
  activateTab(index);
  refreshSheetEditor();
}

function refreshSheetEditor() {
  const root = document.getElementById('sheetEditorRoot');
  if (!root) return;
  root.outerHTML = renderSheetEditorHtml(state.sheetMeta.loadedPath, '');
  attachSheetHandlers();
}

function openSheetNameDialog(rename) {
  const m = state.sheetMeta, current = m.sheets[m.index];
  let n = m.sheets.length+1;
  while (m.sheets.some(t=>t.name.toLowerCase()==='sheet'+n)) n++;
  const action = rename ? 'Rename' : 'Add';
  openModal(
    '<h3>'+action+' sheet</h3>'+
    '<label for="sheetName">Sheet name</label>'+
    '<input id="sheetName" autofocus autocomplete="off">'+
    '<p id="sheetNameError" role="alert"></p>'+
    '<div class="row"><button id="confirmSheetName" class="primary">'+action+'</button>'+
    '<button data-ui-click="[&quot;closeModal&quot;]">Cancel</button></div>');
  const input = document.getElementById('sheetName');
  input.value = rename ? current.name : 'Sheet'+n;
  input.select();
  document.getElementById('confirmSheetName').onclick = () => {
    if (state.sheetMeta !== m || m.sheets[m.index] !== current) return closeModal();
    const error = rename ? renameSheet(input.value) : addSheet(input.value);
    if (!error) return closeModal();
    document.getElementById('sheetNameError').textContent = error;
    input.focus();
  };
}

function sheetNameError(name, tabs, except) {
  if (!name) return 'Enter a sheet name.';
  if (/[!:\[\]\\/?*\n\r]/.test(name)) return 'Sheet names cannot contain ! : [ ] \\ / ? or *.';
  if (tabs.some(t=>t!==except && t.name.toLowerCase()===name.toLowerCase()))
    return 'A sheet with this name already exists.';
}

function addSheet(name) {
  const tabs = syncActiveTab();
  name = name.trim();
  const error = sheetNameError(name,tabs);
  if (error) return error;
  pushSheetUndo();
  tabs.push({name, ...loadSheetPayload('')});
  switchSheet(tabs.length-1);
}

function renameSheet(name) {
  const tabs = syncActiveTab(), current = tabs[state.sheetMeta.index];
  name = name.trim();
  if (name === current.name) return;
  const error = sheetNameError(name,tabs,current);
  if (error) return error;
  pushSheetUndo();
  const old = current.name.toLowerCase();
  const qualifier = /^[a-z_][\w.]*$/i.test(name) ? name : "'"+name.replaceAll("'","''")+"'";
  for (const tab of tabs) {
    for (const row of tab.grid) {
      row.forEach((raw,c)=>{
        if (typeof raw !== 'string' || !raw.trimStart().startsWith('=')) return;
        row[c] = raw.replace(sheetRefPattern,(full,prefix)=>{
          if (!prefix || prefix.replace(/^'|'$/g,'').replace(/''/g,"'").toLowerCase()!==old) return full;
          return qualifier+full.slice(prefix.length);
        });
      });
    }
  }
  current.name = name;
  refreshSheetEditor();
}

function saveWorkbook() { return saveLiveDocText(serializeSheetPayload()); }

function referenceGrid(name, local) {
  if (!name) return local;
  const m = state.sheetMeta;
  const i = m?.sheets?.findIndex(t => t.name.toLowerCase() === name.toLowerCase());
  return i === m?.index && i != null ? state.sheetData : m?.sheets?.[i]?.grid;
}

// ============================================================================
// Recursive-Descent Formula Tokenizer & Evaluator (100% CSP-safe)
// ============================================================================

function tokenizeFormula(expr) {
  const toks = [];
  let i = 0;
  while (i < expr.length) {
    const ch = expr[i];
    if (/\s/.test(ch)) { i++; continue; }
    if (ch === '"') {
      let s = ''; i++;
      while (i < expr.length) {
        if (expr[i] === '"' && expr[i + 1] === '"') { s += '"'; i += 2; }
        else if (expr[i] === '"') { i++; break; }
        else { s += expr[i++]; }
      }
      toks.push({ t: 'str', v: s }); continue;
    }
    if (/\d/.test(ch) || (ch === '.' && /\d/.test(expr[i + 1] || ''))) {
      const m = expr.slice(i).match(/^\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/);
      toks.push({ t: 'num', v: parseFloat(m[0]) }); i += m[0].length; continue;
    }
    const two = expr.slice(i, i + 2);
    if (two === '<>' || two === '<=' || two === '>=') {
      toks.push({ t: 'op', v: two }); i += 2; continue;
    }
    if ('+-*/^%=<>&'.includes(ch)) { toks.push({ t: 'op', v: ch }); i++; continue; }
    if ('(),:'.includes(ch)) { toks.push({ t: ch, v: ch }); i++; continue; }
    const qualified = expr.slice(i).match(/^(?:'((?:[^']|'')+)'|([A-Za-z_][\w.]*))!(\$?[A-Za-z]{1,3}\$?\d+)/);
    if (qualified) {
      toks.push({t:'id', sheet:qualified[1]?.replace(/''/g,"'") || qualified[2], v:qualified[3]});
      i += qualified[0].length;
      continue;
    }
    const idm = expr.slice(i).match(/^(\$?[A-Za-z_][A-Za-z0-9_$.]*)/);
    if (idm) {
      const raw = idm[1];
      i += raw.length;
      if (raw.toUpperCase() === 'TRUE') toks.push({ t: 'bool', v: true });
      else if (raw.toUpperCase() === 'FALSE') toks.push({ t: 'bool', v: false });
      else toks.push({ t: 'id', v: raw });
      continue;
    }
    throw new Error('#SYNTAX');
  }
  return toks;
}

class SheetErr { constructor(code) { this.code = code; } }
function isErr(x) { return x instanceof SheetErr; }
function toNum(v) {
  if (isErr(v)) return v;
  if (typeof v === 'number') return v;
  if (typeof v === 'boolean') return v ? 1 : 0;
  if (v === '' || v === null || v === undefined) return 0;
  const n = Number(String(v).replace(/[$,]/g, ''));
  return Number.isFinite(n) ? n : new SheetErr('#VALUE!');
}
function toStr(v) {
  if (isErr(v)) return v;
  if (v === null || v === undefined) return '';
  return String(v);
}

// Cache only during one synchronous render/evaluation. Different tabs may
// use the same coordinates, so each grid gets its own value map.
let calculation;
function calculateSheet(fn) {
  if (calculation) return fn();
  calculation = new WeakMap();
  try { return fn(); } finally { calculation = null; }
}
function evalCellRaw(r, c, grid, visited) {
  if (!grid) return new SheetErr('#REF!');
  if (!calculation) return calculateSheet(()=>evalCellRaw(r,c,grid,visited));
  let values = calculation.get(grid);
  if (!values) calculation.set(grid,values=new Map());
  const id = r+','+c;
  if (values.has(id)) return values.get(id);
  const value = computeCell(r,c,grid,visited);
  if (!isErr(value)) values.set(id,value);
  return value;
}

function computeCell(r, c, grid, visited) {
  if (!grid || r < 0 || c < 0) return new SheetErr('#REF!');
  const m = state.sheetMeta;
  const sheet = grid === state.sheetData ? m?.index ?? 0 : m?.sheets?.findIndex(t => t.grid === grid);
  const key = [sheet,r,c].join(',');
  if (visited.has(key)) return new SheetErr('#REF!');
  const raw = grid[r]?.[c];
  if (raw === undefined || raw === null) return '';
  const s = String(raw).trim();
  if (!s.startsWith('=')) {
    if (s === '') return '';
    if (/^-?\d+(?:\.\d+)?$/.test(s)) return parseFloat(s);
    return s;
  }
  const nextVisited = new Set(visited);
  nextVisited.add(key);
  try {
    const toks = tokenizeFormula(s.slice(1));
    if (!toks.length) return '';
    let pos = 0;
    const peek = () => toks[pos];
    const next = () => toks[pos++];

    function getRangeMatrix(aRef, bRef, source) {
      if (!source) return new SheetErr('#REF!');
      const a = parseCellRef(aRef), b = parseCellRef(bRef);
      if (!a || !b) return new SheetErr('#REF!');
      const r1 = Math.min(a.r, b.r), r2 = Math.max(a.r, b.r);
      const c1 = Math.min(a.c, b.c), c2 = Math.max(a.c, b.c);
      if (r1 < 0 || !Number.isSafeInteger(r2) || (r2-r1+1)*(c2-c1+1)>100000) return new SheetErr('#REF!');
      const mat = [];
      for (let rr = r1; rr <= r2; rr++) {
        const row = [];
        for (let cc = c1; cc <= c2; cc++) row.push(evalCellRaw(rr, cc, source, nextVisited));
        mat.push(row);
      }
      return mat;
    }

    function flattenArgs(args) {
      const out = [];
      for (const a of args) {
        if (a && a.__range) {
          for (const row of a.mat) for (const cell of row) out.push(cell);
        } else out.push(a);
      }
      return out;
    }

    function numsFromArgs(args) {
      const nums = [];
      for (const v of flattenArgs(args)) {
        if (isErr(v)) return v;
        if (typeof v === 'number') nums.push(v);
        else if (typeof v === 'boolean') nums.push(v ? 1 : 0);
      }
      return nums;
    }

    function matchCriteria(cellVal, critRaw) {
      if (isErr(cellVal)) return false;
      const cs = String(critRaw ?? '');
      const m = cs.match(/^(<=|>=|<>|<|>|=)(.*)$/);
      if (m) {
        const op = m[1], rhsRaw = m[2].trim();
        const lhsN = typeof cellVal === 'number' ? cellVal : Number(cellVal);
        const rhsN = Number(rhsRaw);
        const bothNum = cellVal !== '' && Number.isFinite(lhsN) && rhsRaw !== '' && Number.isFinite(rhsN);
        const a = bothNum ? lhsN : String(cellVal).toLowerCase();
        const b = bothNum ? rhsN : rhsRaw.toLowerCase();
        if (op === '=') return a === b;
        if (op === '<>') return a !== b;
        if (op === '<') return a < b;
        if (op === '<=') return a <= b;
        if (op === '>') return a > b;
        if (op === '>=') return a >= b;
      }
      if (typeof cellVal === 'number' && cs !== '' && Number.isFinite(Number(cs))) return cellVal === Number(cs);
      return String(cellVal).toLowerCase() === cs.toLowerCase();
    }

    function callFn(name, argNodes) {
      const fn = name.toUpperCase();
      // Lazy-friendly IF / IFERROR / IFS
      if (fn === 'IF') {
        const cond = evalNode(argNodes[0]); if (isErr(cond)) return cond;
        return cond ? (argNodes[1] ? evalNode(argNodes[1]) : true) : (argNodes[2] ? evalNode(argNodes[2]) : false);
      }
      if (fn === 'IFS') {
        for (let k = 0; k + 1 < argNodes.length; k += 2) {
          const c = evalNode(argNodes[k]); if (isErr(c)) return c;
          if (c) return evalNode(argNodes[k + 1]);
        }
        return new SheetErr('#N/A');
      }
      if (fn === 'IFERROR') {
        const v = evalNode(argNodes[0]);
        return isErr(v) ? (argNodes[1] ? evalNode(argNodes[1]) : '') : v;
      }
      if (fn === 'ISBLANK') {
        const a0 = argNodes[0];
        if (a0 && a0.kind === 'ref') return (referenceGrid(a0.sheet,grid)?.[a0.r]?.[a0.c] ?? '') === '';
        const v = evalNode(a0); return v === '' || v === null || v === undefined;
      }

      const args = argNodes.map(evalNode);
      const firstErr = (arr) => arr.find(isErr);

      if (fn === 'SUM') { const ns = numsFromArgs(args); return isErr(ns) ? ns : ns.reduce((a, b) => a + b, 0); }
      if (fn === 'PRODUCT') { const ns = numsFromArgs(args); return isErr(ns) ? ns : (ns.length ? ns.reduce((a, b) => a * b, 1) : 0); }
      if (fn === 'AVERAGE' || fn === 'AVG') { const ns = numsFromArgs(args); if (isErr(ns)) return ns; return ns.length ? ns.reduce((a, b) => a + b, 0) / ns.length : new SheetErr('#DIV/0!'); }
      if (fn === 'MIN') { const ns = numsFromArgs(args); if (isErr(ns)) return ns; return ns.length ? Math.min(...ns) : 0; }
      if (fn === 'MAX') { const ns = numsFromArgs(args); if (isErr(ns)) return ns; return ns.length ? Math.max(...ns) : 0; }
      if (fn === 'MEDIAN') {
        const ns = numsFromArgs(args); if (isErr(ns)) return ns; if (!ns.length) return new SheetErr('#NUM!');
        ns.sort((a, b) => a - b); const mid = Math.floor(ns.length / 2);
        return ns.length % 2 ? ns[mid] : (ns[mid - 1] + ns[mid]) / 2;
      }
      if (fn === 'COUNT') { const ns = numsFromArgs(args); return isErr(ns) ? ns : ns.length; }
      if (fn === 'COUNTA') { return flattenArgs(args).filter(v => v !== '' && v !== null && v !== undefined).length; }
      if (fn === 'COUNTBLANK') { return flattenArgs(args).filter(v => v === '' || v === null || v === undefined).length; }
      if (fn === 'STDEV' || fn === 'VAR') {
        const ns = numsFromArgs(args); if (isErr(ns)) return ns; if (ns.length < 2) return new SheetErr('#DIV/0!');
        const mean = ns.reduce((a, b) => a + b, 0) / ns.length;
        const v = ns.reduce((acc, x) => acc + (x - mean) ** 2, 0) / (ns.length - 1);
        return fn === 'VAR' ? v : Math.sqrt(v);
      }
      if (fn === 'COUNTIF' || fn === 'SUMIF' || fn === 'AVERAGEIF') {
        const r1 = args[0]?.__range ? args[0].mat.flat() : [args[0]];
        const crit = args[1];
        const sumMat = args[2]?.__range ? args[2].mat.flat() : r1;
        let cnt = 0, sum = 0;
        for (let k = 0; k < r1.length; k++) {
          if (matchCriteria(r1[k], crit)) {
            cnt++;
            if (typeof sumMat[k] === 'number') sum += sumMat[k];
          }
        }
        if (fn === 'COUNTIF') return cnt;
        if (fn === 'SUMIF') return sum;
        return cnt ? sum / cnt : new SheetErr('#DIV/0!');
      }
      if (fn === 'AND') { const fs = flattenArgs(args); const e = firstErr(fs); return e || fs.every(Boolean); }
      if (fn === 'OR') { const fs = flattenArgs(args); const e = firstErr(fs); return e || fs.some(Boolean); }
      if (fn === 'XOR') { const fs = flattenArgs(args); const e = firstErr(fs); return e || (fs.filter(Boolean).length % 2 === 1); }
      if (fn === 'NOT') { return isErr(args[0]) ? args[0] : !args[0]; }
      if (fn === 'ISNUMBER') { return typeof args[0] === 'number'; }

      if (fn === 'ABS') { const n = toNum(args[0]); return isErr(n) ? n : Math.abs(n); }
      if (fn === 'INT') { const n = toNum(args[0]); return isErr(n) ? n : Math.floor(n); }
      if (fn === 'SIGN') { const n = toNum(args[0]); return isErr(n) ? n : Math.sign(n); }
      if (fn === 'SQRT') { const n = toNum(args[0]); if (isErr(n)) return n; return n < 0 ? new SheetErr('#NUM!') : Math.sqrt(n); }
      if (fn === 'POWER') { const b = toNum(args[0]), p = toNum(args[1]); return isErr(b) ? b : isErr(p) ? p : Math.pow(b, p); }
      if (fn === 'MOD') { const a = toNum(args[0]), b = toNum(args[1]); if (isErr(a)) return a; if (isErr(b)) return b; return b === 0 ? new SheetErr('#DIV/0!') : a % b; }
      if (fn === 'ROUND' || fn === 'ROUNDUP' || fn === 'ROUNDDOWN') {
        const n = toNum(args[0]); const d = args[1] !== undefined ? toNum(args[1]) : 0;
        if (isErr(n)) return n; if (isErr(d)) return d;
        const f = Math.pow(10, Math.trunc(d));
        if (fn === 'ROUND') return Math.round(n * f) / f;
        if (fn === 'ROUNDUP') return (n >= 0 ? Math.ceil(n * f) : Math.floor(n * f)) / f;
        return Math.trunc(n * f) / f;
      }
      if (fn === 'FLOOR' || fn === 'CEIL' || fn === 'CEILING') {
        const n = toNum(args[0]); const sig = args[1] !== undefined ? toNum(args[1]) : 1;
        if (isErr(n)) return n; if (isErr(sig) || sig === 0) return new SheetErr('#DIV/0!');
        return (fn === 'FLOOR' ? Math.floor(n / sig) : Math.ceil(n / sig)) * sig;
      }
      if (fn === 'PI') return Math.PI;
      if (fn === 'RAND') return Math.random();

      if (fn === 'CONCAT' || fn === 'CONCATENATE') {
        const fs = flattenArgs(args); const e = firstErr(fs); return e || fs.map(toStr).join('');
      }
      if (fn === 'TEXTJOIN') {
        const delim = toStr(args[0]), ignoreEmpty = Boolean(args[1]);
        const fs = flattenArgs(args.slice(2)).map(toStr);
        return (ignoreEmpty ? fs.filter(x => x !== '') : fs).join(delim);
      }
      if (fn === 'LEN') return toStr(args[0]).length;
      if (fn === 'LOWER') return toStr(args[0]).toLowerCase();
      if (fn === 'UPPER') return toStr(args[0]).toUpperCase();
      if (fn === 'TRIM') return toStr(args[0]).trim().replace(/\s+/g, ' ');
      if (fn === 'LEFT') { const s = toStr(args[0]), n = args[1] !== undefined ? Math.max(0, toNum(args[1])) : 1; return s.slice(0, n); }
      if (fn === 'RIGHT') { const s = toStr(args[0]), n = args[1] !== undefined ? Math.max(0, toNum(args[1])) : 1; return n === 0 ? '' : s.slice(-n); }
      if (fn === 'MID') { const s = toStr(args[0]), st = Math.max(1, toNum(args[1])), l = Math.max(0, toNum(args[2])); return s.slice(st - 1, st - 1 + l); }
      if (fn === 'SUBSTITUTE') return toStr(args[0]).split(toStr(args[1])).join(toStr(args[2]));
      if (fn === 'FIND') { const idx = toStr(args[1]).indexOf(toStr(args[0])); return idx >= 0 ? idx + 1 : new SheetErr('#VALUE!'); }

      if (fn === 'VLOOKUP') {
        const key = args[0], mat = args[1]?.__range ? args[1].mat : null, colIdx = toNum(args[2]);
        if (!mat || isErr(colIdx) || colIdx < 1 || colIdx > (mat[0]?.length || 0)) return new SheetErr('#REF!');
        for (const row of mat) {
          if (String(row[0]).toLowerCase() === String(key).toLowerCase()) return row[colIdx - 1];
        }
        return new SheetErr('#N/A');
      }
      if (fn === 'HLOOKUP') {
        const key = args[0], mat = args[1]?.__range ? args[1].mat : null, rowIdx = toNum(args[2]);
        if (!mat || isErr(rowIdx) || rowIdx < 1 || rowIdx > mat.length) return new SheetErr('#REF!');
        for (let cc = 0; cc < (mat[0]?.length || 0); cc++) {
          if (String(mat[0][cc]).toLowerCase() === String(key).toLowerCase()) return mat[rowIdx - 1][cc];
        }
        return new SheetErr('#N/A');
      }
      if (fn === 'INDEX') {
        const mat = args[0]?.__range ? args[0].mat : null;
        const rr = toNum(args[1]), cc = args[2] !== undefined ? toNum(args[2]) : 1;
        if (!mat || isErr(rr) || isErr(cc) || rr < 1 || cc < 1 || rr > mat.length || cc > (mat[0]?.length || 0)) return new SheetErr('#REF!');
        return mat[rr - 1][cc - 1];
      }
      if (fn === 'MATCH') {
        const key = args[0], mat = args[1]?.__range ? args[1].mat.flat() : [];
        const idx = mat.findIndex(v => String(v).toLowerCase() === String(key).toLowerCase());
        return idx >= 0 ? idx + 1 : new SheetErr('#N/A');
      }

      if (fn === 'TODAY') {
        const d = new Date();
        return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
      }
      if (fn === 'NOW') return new Date().toLocaleString();
      if (fn === 'DATE') {
        const d = new Date(toNum(args[0]), toNum(args[1]) - 1, toNum(args[2]));
        return isNaN(d.getTime()) ? new SheetErr('#VALUE!') : `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
      }
      if (fn === 'YEAR' || fn === 'MONTH' || fn === 'DAY') {
        const d = new Date(toStr(args[0]));
        if (isNaN(d.getTime())) return new SheetErr('#VALUE!');
        if (fn === 'YEAR') return d.getFullYear();
        if (fn === 'MONTH') return d.getMonth() + 1;
        return d.getDate();
      }

      // Financial Payment & Interest Functions
      const calcPmt = (rate, nper, pv, fv = 0, type = 0) => {
        if (nper === 0) return NaN;
        if (rate === 0) return -(pv + fv) / nper;
        const pvif = Math.pow(1 + rate, nper);
        let pmt = rate * (pv * pvif + fv) / (pvif - 1);
        if (type === 1) pmt /= (1 + rate);
        return -pmt;
      };
      const calcFv = (rate, nper, pmt, pv = 0, type = 0) => {
        if (rate === 0) return -(pv + pmt * nper);
        const pvif = Math.pow(1 + rate, nper);
        return -(pv * pvif + pmt * (1 + rate * type) * (pvif - 1) / rate);
      };
      const calcIpmt = (rate, per, nper, pv, fv = 0, type = 0) => {
        if (per < 1 || per > nper) return NaN;
        if (rate === 0) return 0;
        if (per === 1 && type === 1) return 0;
        const pmt = calcPmt(rate, nper, pv, fv, type);
        let ipmt = type === 1
          ? calcFv(rate, per - 2, pmt, pv, 1) * rate
          : calcFv(rate, per - 1, pmt, pv, 0) * rate;
        if (type === 1) ipmt /= (1 + rate);
        return ipmt;
      };

      if (fn === 'PMT') {
        const rate = toNum(args[0]), nper = toNum(args[1]), pv = toNum(args[2]);
        const fv = args[3] !== undefined ? toNum(args[3]) : 0;
        const type = args[4] !== undefined ? toNum(args[4]) : 0;
        if ([rate, nper, pv, fv, type].some(isErr) || nper <= 0) return new SheetErr('#NUM!');
        const res = calcPmt(rate, nper, pv, fv, type ? 1 : 0);
        return Number.isFinite(res) ? res : new SheetErr('#NUM!');
      }
      if (fn === 'IPMT') {
        const rate = toNum(args[0]), per = toNum(args[1]), nper = toNum(args[2]), pv = toNum(args[3]);
        const fv = args[4] !== undefined ? toNum(args[4]) : 0;
        const type = args[5] !== undefined ? toNum(args[5]) : 0;
        if ([rate, per, nper, pv, fv, type].some(isErr) || per < 1 || per > nper) return new SheetErr('#NUM!');
        const res = calcIpmt(rate, per, nper, pv, fv, type ? 1 : 0);
        return Number.isFinite(res) ? res : new SheetErr('#NUM!');
      }
      if (fn === 'PPMT') {
        const rate = toNum(args[0]), per = toNum(args[1]), nper = toNum(args[2]), pv = toNum(args[3]);
        const fv = args[4] !== undefined ? toNum(args[4]) : 0;
        const type = args[5] !== undefined ? toNum(args[5]) : 0;
        if ([rate, per, nper, pv, fv, type].some(isErr) || per < 1 || per > nper) return new SheetErr('#NUM!');
        const t = type ? 1 : 0;
        const res = calcPmt(rate, nper, pv, fv, t) - calcIpmt(rate, per, nper, pv, fv, t);
        return Number.isFinite(res) ? res : new SheetErr('#NUM!');
      }
      if (fn === 'PV') {
        const rate = toNum(args[0]), nper = toNum(args[1]), pmt = toNum(args[2]);
        const fv = args[3] !== undefined ? toNum(args[3]) : 0;
        const type = args[4] !== undefined ? toNum(args[4]) : 0;
        if ([rate, nper, pmt, fv, type].some(isErr)) return new SheetErr('#NUM!');
        if (rate === 0) return -(pmt * nper + fv);
        const pvif = Math.pow(1 + rate, nper);
        const t = type ? 1 : 0;
        return -(fv + pmt * (1 + rate * t) * ((pvif - 1) / rate)) / pvif;
      }
      if (fn === 'FV') {
        const rate = toNum(args[0]), nper = toNum(args[1]), pmt = toNum(args[2]);
        const pv = args[3] !== undefined ? toNum(args[3]) : 0;
        const type = args[4] !== undefined ? toNum(args[4]) : 0;
        if ([rate, nper, pmt, pv, type].some(isErr)) return new SheetErr('#NUM!');
        return calcFv(rate, nper, pmt, pv, type ? 1 : 0);
      }
      if (fn === 'NPER') {
        const rate = toNum(args[0]), pmt = toNum(args[1]), pv = toNum(args[2]);
        const fv = args[3] !== undefined ? toNum(args[3]) : 0;
        const type = args[4] !== undefined ? toNum(args[4]) : 0;
        if ([rate, pmt, pv, fv, type].some(isErr)) return new SheetErr('#NUM!');
        if (rate === 0) return pmt === 0 ? new SheetErr('#DIV/0!') : -(pv + fv) / pmt;
        const t = type ? 1 : 0;
        const z = pmt * (1 + rate * t) / rate;
        const num = z - fv, den = pv + z;
        if (den === 0 || num / den <= 0) return new SheetErr('#NUM!');
        return Math.log(num / den) / Math.log(1 + rate);
      }
      if (fn === 'RATE') {
        const nper = toNum(args[0]), pmt = toNum(args[1]), pv = toNum(args[2]);
        const fv = args[3] !== undefined ? toNum(args[3]) : 0;
        const type = args[4] !== undefined ? toNum(args[4]) : 0;
        let r = args[5] !== undefined ? toNum(args[5]) : 0.1;
        if ([nper, pmt, pv, fv, type, r].some(isErr) || nper <= 0) return new SheetErr('#NUM!');
        const t = type ? 1 : 0;
        for (let iter = 0; iter < 60; iter++) {
          if (Math.abs(r) < 1e-10) r = 1e-10;
          const pvif = Math.pow(1 + r, nper);
          const y = pv * pvif + pmt * (1 + r * t) * (pvif - 1) / r + fv;
          const dy = pv * nper * Math.pow(1 + r, nper - 1)
            + pmt * ((1 + r * t) * (nper * Math.pow(1 + r, nper - 1) * r - (pvif - 1)) / (r * r) + t * (pvif - 1) / r);
          if (Math.abs(dy) < 1e-12) break;
          const next = r - y / dy;
          if (!Number.isFinite(next) || next <= -1) return new SheetErr('#NUM!');
          if (Math.abs(next - r) < 1e-9) return next;
          r = next;
        }
        return Number.isFinite(r) ? r : new SheetErr('#NUM!');
      }
      if (fn === 'CUMIPMT' || fn === 'CUMPRINC') {
        const rate = toNum(args[0]), nper = toNum(args[1]), pv = toNum(args[2]);
        const start = Math.trunc(toNum(args[3])), end = Math.trunc(toNum(args[4]));
        const type = Math.trunc(toNum(args[5]));
        if ([rate, nper, pv, start, end, type].some(isErr) || rate <= 0 || nper <= 0 || pv <= 0 || start < 1 || end < start || end > nper || (type !== 0 && type !== 1)) {
          return new SheetErr('#NUM!');
        }
        const pmt = calcPmt(rate, nper, pv, 0, type);
        let sum = 0;
        for (let p = start; p <= end; p++) {
          const ip = calcIpmt(rate, p, nper, pv, 0, type);
          sum += (fn === 'CUMIPMT') ? ip : (pmt - ip);
        }
        return sum;
      }
      if (fn === 'EFFECT') {
        const nom = toNum(args[0]), npery = Math.trunc(toNum(args[1]));
        if (isErr(nom) || isErr(npery) || nom <= 0 || npery < 1) return new SheetErr('#NUM!');
        return Math.pow(1 + nom / npery, npery) - 1;
      }
      if (fn === 'NOMINAL') {
        const eff = toNum(args[0]), npery = Math.trunc(toNum(args[1]));
        if (isErr(eff) || isErr(npery) || eff <= 0 || npery < 1) return new SheetErr('#NUM!');
        return npery * (Math.pow(1 + eff, 1 / npery) - 1);
      }
      if (fn === 'NPV') {
        const rate = toNum(args[0]);
        if (isErr(rate) || rate <= -1) return new SheetErr('#NUM!');
        const flows = numericArgs(args.slice(1));
        if (isErr(flows)) return flows;
        let npv = 0;
        for (let i = 0; i < flows.length; i++) npv += flows[i] / Math.pow(1 + rate, i + 1);
        return npv;
      }
      if (fn === 'IRR') {
        const flows = numericArgs([args[0]]);
        if (isErr(flows) || flows.length < 2) return new SheetErr('#NUM!');
        let r = args[1] !== undefined ? toNum(args[1]) : 0.1;
        if (isErr(r)) return r;
        for (let iter = 0; iter < 60; iter++) {
          let npv = 0, dnpv = 0;
          for (let i = 0; i < flows.length; i++) {
            const denom = Math.pow(1 + r, i);
            npv += flows[i] / denom;
            if (i > 0) dnpv -= i * flows[i] / Math.pow(1 + r, i + 1);
          }
          if (Math.abs(dnpv) < 1e-12) break;
          const next = r - npv / dnpv;
          if (!Number.isFinite(next) || next <= -1) return new SheetErr('#NUM!');
          if (Math.abs(next - r) < 1e-8) return next;
          r = next;
        }
        return new SheetErr('#NUM!');
      }
      return new SheetErr('#NAME?');
    }

    // AST Parser
    function parseCmp() {
      let left = parseConcat();
      while (peek() && peek().t === 'op' && ['=', '<>', '<', '<=', '>', '>='].includes(peek().v)) {
        const op = next().v;
        left = { kind: 'bin', op, left, right: parseConcat() };
      }
      return left;
    }
    function parseConcat() {
      let left = parseAdd();
      while (peek() && peek().t === 'op' && peek().v === '&') { next(); left = { kind: 'bin', op: '&', left, right: parseAdd() }; }
      return left;
    }
    function parseAdd() {
      let left = parseMul();
      while (peek() && peek().t === 'op' && (peek().v === '+' || peek().v === '-')) {
        const op = next().v; left = { kind: 'bin', op, left, right: parseMul() };
      }
      return left;
    }
    function parseMul() {
      let left = parsePow();
      while (peek() && peek().t === 'op' && (peek().v === '*' || peek().v === '/')) {
        const op = next().v; left = { kind: 'bin', op, left, right: parsePow() };
      }
      return left;
    }
    function parsePow() {
      let left = parseUnary();
      if (peek() && peek().t === 'op' && peek().v === '^') { next(); return { kind: 'bin', op: '^', left, right: parsePow() }; }
      return left;
    }
    function parseUnary() {
      if (peek() && peek().t === 'op' && (peek().v === '-' || peek().v === '+')) {
        const op = next().v; return { kind: 'unary', op, arg: parseUnary() };
      }
      let node = parsePrimary();
      while (peek() && peek().t === 'op' && peek().v === '%') { next(); node = { kind: 'pct', arg: node }; }
      return node;
    }
    function parsePrimary() {
      const tk = peek();
      if (!tk) throw new Error('#SYNTAX');
      if (tk.t === 'num' || tk.t === 'str' || tk.t === 'bool') { next(); return { kind: 'lit', v: tk.v }; }
      if (tk.t === '(') {
        next(); const inner = parseCmp();
        if (!peek() || peek().t !== ')') throw new Error('#SYNTAX');
        next(); return inner;
      }
      if (tk.t === 'id') {
        next();
        if (peek() && peek().t === '(') {
          next();
          const args = [];
          if (peek() && peek().t !== ')') {
            args.push(parseCmp());
            while (peek() && peek().t === ',') { next(); args.push(parseCmp()); }
          }
          if (!peek() || peek().t !== ')') throw new Error('#SYNTAX');
          next();
          return { kind: 'call', name: tk.v, args };
        }
        if (peek() && peek().t === ':') {
          next();
          const endTk = next();
          if (!endTk || endTk.t !== 'id') throw new Error('#REF!');
          if (endTk.sheet && endTk.sheet.toLowerCase() !== tk.sheet?.toLowerCase()) throw new Error('#REF!');
          return { kind: 'range', a: tk.v, b: endTk.v, sheet:tk.sheet };
        }
        const ref = parseCellRef(tk.v);
        if (!ref) throw new Error('#NAME?');
        return { kind: 'ref', sheet:tk.sheet, r: ref.r, c: ref.c };
      }
      throw new Error('#SYNTAX');
    }

    function evalNode(node) {
      if (node.kind === 'lit') return node.v;
      if (node.kind === 'ref') return evalCellRaw(node.r, node.c, referenceGrid(node.sheet,grid), nextVisited);
      if (node.kind === 'range') {
        const mat = getRangeMatrix(node.a, node.b, referenceGrid(node.sheet,grid));
        return isErr(mat) ? mat : { __range: true, mat };
      }
      if (node.kind === 'call') return callFn(node.name, node.args);
      if (node.kind === 'unary') {
        const v = toNum(evalNode(node.arg));
        return isErr(v) ? v : (node.op === '-' ? -v : v);
      }
      if (node.kind === 'pct') {
        const v = toNum(evalNode(node.arg));
        return isErr(v) ? v : v / 100;
      }
      if (node.kind === 'bin') {
        const l = evalNode(node.left); if (isErr(l)) return l;
        const r = evalNode(node.right); if (isErr(r)) return r;
        if (node.op === '&') return toStr(l) + toStr(r);
        if (['=', '<>', '<', '<=', '>', '>='].includes(node.op)) {
          const a = typeof l === 'string' ? l.toLowerCase() : l;
          const b = typeof r === 'string' ? r.toLowerCase() : r;
          if (node.op === '=') return a === b;
          if (node.op === '<>') return a !== b;
          if (node.op === '<') return a < b;
          if (node.op === '<=') return a <= b;
          if (node.op === '>') return a > b;
          return a >= b;
        }
        const a = toNum(l); if (isErr(a)) return a;
        const b = toNum(r); if (isErr(b)) return b;
        if (node.op === '+') return a + b;
        if (node.op === '-') return a - b;
        if (node.op === '*') return a * b;
        if (node.op === '/') return b === 0 ? new SheetErr('#DIV/0!') : a / b;
        if (node.op === '^') return Math.pow(a, b);
      }
      return new SheetErr('#ERR');
    }

    const ast = parseCmp();
    if (pos < toks.length) return new SheetErr('#SYNTAX');
    return evalNode(ast);
  } catch (e) {
    return new SheetErr(e.message?.startsWith('#') ? e.message : '#ERR');
  }
}

function formatSheetValue(val, style = {}) {
  if (isErr(val)) return val.code;
  if (val === '' || val === null || val === undefined) return '';
  if (typeof val === 'boolean') return val ? 'TRUE' : 'FALSE';
  if (typeof val === 'number') {
    if (!Number.isFinite(val)) return '#ERR';
    const fmt = style.numFmt || 'auto';
    if (fmt === 'currency') return '$' + val.toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
    if (fmt === 'percent') return (val * 100).toFixed(1) + '%';
    if (fmt === 'fixed2') return val.toFixed(2);
    return Number.isInteger(val) ? String(val) : String(Number(val.toFixed(6)));
  }
  return String(val);
}

function evalSheetCellDisplay(r, c, grid, styles) {
  const val = evalCellRaw(r, c, grid, new Set());
  return formatSheetValue(val, styles?.[cellCoord(r, c)]);
}

// Shift cell references in formulas when rows or columns are inserted/deleted!
function shiftFormulaRefs(grid, axis, atIdx, delta) {
  const tabs = syncActiveTab(), active = tabs[state.sheetMeta.index];
  function shift(ref) {
    const cell = parseCellRef(ref);
    if (axis==='row' && cell.r>=atIdx) cell.r+=delta;
    if (axis==='col' && cell.c>=atIdx) cell.c+=delta;
    return formatPastedCellRef(cell.r,cell.c,ref.startsWith('$'),/\$\d+$/.test(ref));
  }
  for (const tab of tabs) {
    tab.grid = tab.grid.map(row=>row.map(raw=>{
      if (!String(raw).trim().startsWith('=')) return raw;
      return raw.replace(sheetRefPattern,(full,name,a,b)=>{
        if (!a) return full;
        const target = name ? name.replace(/^'|'$/g,'').replace(/''/g,"'") : tab.name;
        if (target.toLowerCase()!==active.name.toLowerCase()) return full;
        return (name ? name+'!' : '')+shift(a)+(b ? ':'+shift(b) : '');
      });
    }));
  }
  return active.grid;
}

function shiftStylesMap(styles, axis, atIdx, delta) {
  const next = {};
  for (const [coord, st] of Object.entries(styles || {})) {
    const parsed = parseCellRef(coord);
    if (!parsed) continue;
    let { r, c } = parsed;
    if (axis === 'row') {
      if (delta < 0 && r === atIdx) continue;
      if (r >= atIdx) r += delta;
    } else {
      if (delta < 0 && c === atIdx) continue;
      if (c >= atIdx) c += delta;
    }
    if (r >= 0 && c >= 0) next[cellCoord(r, c)] = st;
  }
  return next;
}

// ============================================================================
// Sheet State, Undo/Redo, Selection, Context Menu, Autocomplete & Resize
// ============================================================================

function ensureSheetState(filePath, contentStr, pushed = false) {
  let selected;
  if (state.sheetMeta && state.sheetMeta.loadedPath === filePath && Array.isArray(state.sheetData)) {
    if (!pushed || state.docDirty || contentStr === serializeSheetPayload()) return;
    selected = state.sheetMeta.sheets[state.sheetMeta.index].name;
  }
  const sheets = readWorkbook(contentStr);
  const parsed = sheets[0];
  state.sheetData = parsed.grid;
  state.sheetMeta = {
    loadedPath: filePath, sheets, index:0,
    colWidths: parsed.colWidths || {},
    styles: parsed.styles || {},
    charts: parsed.charts || [],
    freezeHeader: !!parsed.freezeHeader,
    active: { r: 0, c: 0 },
    selection: { r1: 0, c1: 0, r2: 0, c2: 0, mode: 'cell' },
    dragMode: null,
    undoStack: [],
    redoStack: [],
    clipboardMatrix: null,
    clipboardPayload: null,
    acMatches: [],
    acIdx: 0,
  };
  const index = sheets.findIndex(tab=>tab.name===selected);
  if (index>0) activateTab(index);
}

function getNormalizedSelection() {
  const sel = state.sheetMeta?.selection || { r1: 0, c1: 0, r2: 0, c2: 0, mode: 'cell' };
  return {
    minR: Math.min(sel.r1, sel.r2),
    maxR: Math.max(sel.r1, sel.r2),
    minC: Math.min(sel.c1, sel.c2),
    maxC: Math.max(sel.c1, sel.c2),
    mode: sel.mode || 'cell',
  };
}

function selectionLabel() {
  const { minR, maxR, minC, maxC } = getNormalizedSelection();
  if (minR === maxR && minC === maxC) return cellCoord(minR, minC);
  return `${cellCoord(minR, minC)}:${cellCoord(maxR, maxC)}`;
}

function pushSheetUndo() {
  const snap = serializeSheetPayload(true);
  const st = state.sheetMeta;
  if (st.undoStack[st.undoStack.length - 1] !== snap) {
    st.undoStack.push(snap);
    if (st.undoStack.length > 40) st.undoStack.shift();
    st.redoStack = [];
  }
  window.markDocDirty?.();
}

function sheetUndo() {
  const st = state.sheetMeta;
  if (!st.undoStack.length) return toast('Nothing to undo');
  st.redoStack.push(serializeSheetPayload(true));
  restoreWorkbook(st.undoStack.pop());
  window.markDocDirty?.();
  render();
}

function sheetRedo() {
  const st = state.sheetMeta;
  if (!st.redoStack.length) return toast('Nothing to redo');
  st.undoStack.push(serializeSheetPayload(true));
  restoreWorkbook(st.redoStack.pop());
  window.markDocDirty?.();
  render();
}

function renderSheetEditorHtml(filePath, rawContent, pushed = false) {
  return calculateSheet(()=>sheetEditorMarkup(filePath,rawContent,pushed));
}
function sheetEditorMarkup(filePath,rawContent,pushed) {
  ensureSheetState(filePath, rawContent, pushed);
  const grid = state.sheetData;
  const cols = grid[0]?.length || 8;
  const active = state.sheetMeta.active || { r: 0, c: 0 };
  const activeCoord = cellCoord(active.r, active.c);
  const sel = getNormalizedSelection();
  const activeRaw = grid[active.r]?.[active.c] ?? '';
  const activeStyle = state.sheetMeta.styles[activeCoord] || {};

  return `
    <div class="card" id="sheetEditorRoot" data-path="${esc(filePath)}" tabindex="0">
      <div class="row-wrap u-row-between u-mb-8">
        <div class="row-wrap sheet-tools">
          <details id="sheetFile">
            <summary>File ▾</summary>
            <div class="sheet-file-panel">
              <strong>Workbook</strong>
              <button data-import="sheetOds">Import ODS…</button>
              <button data-ui-click="[&quot;exportOds&quot;]">Export ODS</button>
              <strong>Current sheet</strong>
              <button data-import="sheetCsv">Import CSV…</button>
              <button data-ui-click="[&quot;exportSheetCsv&quot;,true]">Export CSV (values)</button>
              <button data-ui-click="[&quot;exportSheetCsv&quot;,false]">Export CSV (formulas)</button>
            </div>
          </details>
          <input id="sheetOds" type="file" accept=".ods" class="hidden" data-ui-change="[&quot;importOds&quot;,&quot;$el&quot;]" />
          <input id="sheetCsv" type="file" accept=".csv,text/csv" class="hidden" data-ui-change="[&quot;importCsvIntoSheet&quot;,&quot;$el&quot;]" />
          <button class="sm" data-ui-click="[&quot;sheetUndo&quot;]" title="Undo (Ctrl+Z)">↶ Undo</button>
          <button class="sm" data-ui-click="[&quot;sheetRedo&quot;]" title="Redo (Ctrl+Y)">↷ Redo</button>
          <span class="sheet-sep"></span>
          <button class="sm ${activeStyle.bold ? 'primary' : ''}" data-ui-click="[&quot;toggleCellStyle&quot;,&quot;bold&quot;]" title="Bold"><b>B</b></button>
          <button class="sm ${activeStyle.align === 'left' ? 'primary' : ''}" data-ui-click="[&quot;setCellStyle&quot;,&quot;align&quot;,&quot;left&quot;]" title="Align Left">◧</button>
          <button class="sm ${activeStyle.align === 'center' ? 'primary' : ''}" data-ui-click="[&quot;setCellStyle&quot;,&quot;align&quot;,&quot;center&quot;]" title="Align Center">◫</button>
          <button class="sm ${activeStyle.align === 'right' ? 'primary' : ''}" data-ui-click="[&quot;setCellStyle&quot;,&quot;align&quot;,&quot;right&quot;]" title="Align Right">◨</button>
          <select data-ui-change="[&quot;setCellStyle&quot;,&quot;numFmt&quot;,&quot;$value&quot;]" class="u-2bbf1ee7">
            <option value="auto" ${(activeStyle.numFmt || 'auto') === 'auto' ? 'selected' : ''}>Fmt: Auto</option>
            <option value="currency" ${activeStyle.numFmt === 'currency' ? 'selected' : ''}>Fmt: $ USD</option>
            <option value="percent" ${activeStyle.numFmt === 'percent' ? 'selected' : ''}>Fmt: %</option>
            <option value="fixed2" ${activeStyle.numFmt === 'fixed2' ? 'selected' : ''}>Fmt: 0.00</option>
          </select>
          <select data-ui-change="[&quot;setCellStyle&quot;,&quot;bg&quot;,&quot;$value&quot;]" class="u-ed72be4f">
            <option value="" ${!activeStyle.bg ? 'selected' : ''}>Fill: None</option>
            <option value="#17253b" ${activeStyle.bg === '#17253b' ? 'selected' : ''}>Blue</option>
            <option value="#142d1f" ${activeStyle.bg === '#142d1f' ? 'selected' : ''}>Green</option>
            <option value="#30240b" ${activeStyle.bg === '#30240b' ? 'selected' : ''}>Amber</option>
            <option value="#36161a" ${activeStyle.bg === '#36161a' ? 'selected' : ''}>Red</option>
          </select>
          <button class="sm" data-ui-click="[&quot;sheetAutoFill&quot;]" title="Extend formula from upper-left cell">Auto-fill</button>
          <button class="sm" data-ui-click="[&quot;openAddChartModal&quot;]" title="Create Bar, Line, Pie, or X-Y Chart">Add chart</button>
          <button class="sm ${state.sheetMeta.freezeHeader ? 'primary' : ''}" data-ui-click="[&quot;uiToggleFreezeHeader&quot;]">Freeze Row 1</button>
          <button class="sm" data-ui-click="[&quot;openSheetFindReplaceModal&quot;]">Find/Replace</button>
          <button class="sm primary" data-ui-click="[&quot;saveWorkbook&quot;]">Save</button>
        </div>
      </div>

      <div class="sheet-tabs u-mb-8">
        <div class="sheet-strip" role="group" aria-label="Workbook sheets">
        ${state.sheetMeta.sheets.map((t,i) => `<button class="sm ${i===state.sheetMeta.index?'primary':''}" aria-pressed="${i===state.sheetMeta.index}" data-ui-click="[&quot;switchSheet&quot;,${i}]">${esc(t.name)}</button>`).join('')}
        </div>
        <button class="sm" data-ui-click="[&quot;openSheetNameDialog&quot;,false]">+ Sheet</button>
        <button class="sm" data-ui-click="[&quot;openSheetNameDialog&quot;,true]" title="Rename current sheet">Rename</button>
      </div>
      <div class="formula-bar-wrap">
        <span id="sheetActiveAddr" class="formula-addr mono">${selectionLabel()}</span>
        <span class="formula-fx">fx</span>
        <input id="sheetFormulaBar" class="mono" value="${esc(activeRaw)}" placeholder="Enter a value or formula, e.g. =SUM(A1:A5) or ='New York'!B2" />
        <span id="sheetFnHint" class="formula-hint muted"></span>
      </div>

      <div class="sheet-wrap" id="sheetScrollWrap">
        <table class="sheet-table" id="sheetTable">
          <thead>
            <tr>
              <th class="sheet-corner" data-ui-click="[&quot;selectEntireSheet&quot;]" title="Select all (click) · Right-click row/col headers for options">#</th>
              ${Array.from({ length: cols }, (_, c) => {
                const w = state.sheetMeta.colWidths[c] || 110;
                const colSel = c >= sel.minC && c <= sel.maxC;
                return `<th class="sheet-col-hdr ${colSel ? 'hdr-active' : ''}" data-c="${c}" data-ui-w="${w}px"
                  data-ui-contextmenu="[&quot;openSheetContextMenu&quot;,&quot;$event&quot;,&quot;col&quot;,${c}]">
                  <span>${colIndexToLabel(c)}</span>
                  <div class="col-resize-handle" data-ui-mousedown="[&quot;startColResize&quot;,&quot;$event&quot;,${c}]" data-ui-dblclick="[&quot;autoFitColumn&quot;,${c}]"></div>
                </th>`;
              }).join('')}
            </tr>
          </thead>
          <tbody>
            ${grid.map((row, r) => {
              const rowSel = r >= sel.minR && r <= sel.maxR;
              return `
              <tr class="${(r === 0 && state.sheetMeta.freezeHeader) ? 'frozen-row' : ''}">
                <th class="sheet-row-hdr ${rowSel ? 'hdr-active' : ''}" data-r="${r}"
                  data-ui-contextmenu="[&quot;openSheetContextMenu&quot;,&quot;$event&quot;,&quot;row&quot;,${r}]">${r + 1}</th>
                ${row.map((val, c) => {
                  const coord = cellCoord(r, c);
                  const st = state.sheetMeta.styles[coord] || {};
                  const w = state.sheetMeta.colWidths[c] || 110;
                  const disp = evalSheetCellDisplay(r, c, grid, state.sheetMeta.styles);
                  const isActive = active.r === r && active.c === c;
                  const inRange = r >= sel.minR && r <= sel.maxR && c >= sel.minC && c <= sel.maxC && (sel.minR !== sel.maxR || sel.minC !== sel.maxC);
                  const isFormulaErr = typeof disp === 'string' && disp.startsWith('#');
                  const styleStr = `width:${w}px;min-width:${w}px;` +
                    (st.bold ? 'font-weight:700;' : '') +
                    (st.align ? `text-align:${st.align};` : (typeof evalCellRaw(r, c, grid, new Set()) === 'number' ? 'text-align:right;' : '')) +
                    (st.bg ? `background:${st.bg};` : '') +
                    (isFormulaErr ? 'color:#ffa198;' : '');
                  return `<td data-ui-w="${w}px" class="${isActive ? 'cell-selected' : ''} ${inRange ? 'cell-in-range' : ''}">
                    <input class="sheet-cell-input" data-r="${r}" data-c="${c}" data-ui-css="${styleStr}"
                      value="${esc(disp)}"
                      data-ui-contextmenu="[&quot;openSheetContextMenu&quot;,&quot;$event&quot;,&quot;cell&quot;,${r},${c}]" />
                  </td>`;
                }).join('')}
              </tr>`;
            }).join('')}
          </tbody>
        </table>
      </div>
      <div id="sheetChartsWrap">${renderSheetChartsHtml()}</div>
      <div class="muted u-fs-11-5 u-mt-6">
        Tip: Click or drag row numbers, column letters, or cells to select ranges (Shift+Click to extend). Press Delete to clear, Ctrl+C/X/V to copy/cut/paste, Ctrl+Shift+V to paste transposed. Right-click headers to insert/delete rows or columns.
      </div>
    </div>`;
}

document.addEventListener('click', e => {
  const menu = document.getElementById('sheetFile');
  if (menu?.open && !menu.contains(e.target)) menu.open = false;
});

function attachSheetHandlers() {
  const root = document.getElementById('sheetEditorRoot');
  if (!root) return;
  const fbar = document.getElementById('sheetFormulaBar');

  const strip = root.querySelector('.sheet-strip');
  const activeTab = strip.querySelector('[aria-pressed=true]');
  strip.scrollLeft = activeTab.offsetLeft - (strip.clientWidth-activeTab.offsetWidth)/2;
  const menu = root.querySelector('#sheetFile');
  const dismiss = () => {
    menu.open = false;
    menu.querySelector('summary').focus();
  };
  menu.addEventListener('keydown', e => {
    if (e.key === 'Escape') dismiss();
  });
  menu.addEventListener('focusout', e => {
    if (e.relatedTarget && !menu.contains(e.relatedTarget)) menu.open = false;
  });
  menu.addEventListener('click', e => {
    const button = e.target.closest('button');
    if (!button) return;
    dismiss();
    if (button.dataset.import) document.getElementById(button.dataset.import).click();
  });

  const stopDrag = () => { if (state.sheetMeta) state.sheetMeta.dragMode = null; };
  window.removeEventListener('mouseup', window._sheetStopDrag);
  window._sheetStopDrag = stopDrag;
  window.addEventListener('mouseup', stopDrag);

  // Row header selection (click / Shift+click / drag)
  root.querySelectorAll('.sheet-row-hdr').forEach(th => {
    const r = Number(th.dataset.r);
    th.addEventListener('mousedown', (e) => {
      if (e.button === 2) {
        const s = getNormalizedSelection();
        if (s.mode !== 'row' || r < s.minR || r > s.maxR) selectRowsRange(r, r);
        return;
      }
      e.preventDefault();
      state.sheetMeta.dragMode = 'row';
      if (e.shiftKey) selectRowsRange(state.sheetMeta.selection.r1, r);
      else selectRowsRange(r, r);
      root.focus();
    });
    th.addEventListener('mouseenter', () => {
      if (state.sheetMeta.dragMode === 'row') selectRowsRange(state.sheetMeta.selection.r1, r);
    });
  });

  // Column header selection (click / Shift+click / drag)
  root.querySelectorAll('.sheet-col-hdr').forEach(th => {
    const c = Number(th.dataset.c);
    th.addEventListener('mousedown', (e) => {
      if (e.target.classList.contains('col-resize-handle')) return;
      if (e.button === 2) {
        const s = getNormalizedSelection();
        if (s.mode !== 'col' || c < s.minC || c > s.maxC) selectColsRange(c, c);
        return;
      }
      e.preventDefault();
      state.sheetMeta.dragMode = 'col';
      if (e.shiftKey) selectColsRange(state.sheetMeta.selection.c1, c);
      else selectColsRange(c, c);
      root.focus();
    });
    th.addEventListener('mouseenter', () => {
      if (state.sheetMeta.dragMode === 'col') selectColsRange(state.sheetMeta.selection.c1, c);
    });
  });

  // Multi-cell keyboard shortcuts when range-focused on root
  root.addEventListener('keydown', (e) => {
    if (e.target !== root) return;
    if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); clearSelectedCells(); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'c') { e.preventDefault(); copySelectedCells(); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'x') { e.preventDefault(); cutSelectedCells(); }
    else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === 'v') { e.preventDefault(); pasteTransposedToSelection(); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'v') { e.preventDefault(); pasteToSelection(); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); sheetUndo(); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') { e.preventDefault(); sheetRedo(); }
  });

  root.querySelectorAll('.sheet-cell-input').forEach(inp => {
    const r = Number(inp.dataset.r), c = Number(inp.dataset.c);
    inp.addEventListener('mousedown', (e) => {
      if (e.button === 2) {
        const s = getNormalizedSelection();
        if (r < s.minR || r > s.maxR || c < s.minC || c > s.maxC) {
          setCellSelection(r, c, r, c, 'cell');
        }
        return;
      }
      if (e.shiftKey) {
        e.preventDefault();
        setCellSelection(state.sheetMeta.selection.r1, state.sheetMeta.selection.c1, r, c, 'cell');
        root.focus();
      } else {
        state.sheetMeta.dragMode = 'cell';
        setCellSelection(r, c, r, c, 'cell');
      }
    });
    inp.addEventListener('mouseenter', () => {
      if (state.sheetMeta.dragMode === 'cell') {
        const r1 = state.sheetMeta.selection.r1, c1 = state.sheetMeta.selection.c1;
        if (r !== r1 || c !== c1) {
          setCellSelection(r1, c1, r, c, 'cell');
          root.focus(); // focus container for multi-cell Delete/Copy/Paste
        }
      }
    });
    inp.addEventListener('focus', () => {
      state.sheetMeta.active = { r, c };
      const s = getNormalizedSelection();
      if (s.minR === s.maxR && s.minC === s.maxC) {
        state.sheetMeta.selection = { r1: r, c1: c, r2: r, c2: c, mode: 'cell' };
      }
      document.getElementById('sheetActiveAddr').textContent = selectionLabel();
      fbar.value = state.sheetData[r]?.[c] ?? '';
      inp.value = state.sheetData[r]?.[c] ?? '';
      updateActiveHighlights();
      updateFormulaHintAndAc(inp, inp.value);
    });
    inp.addEventListener('input', () => {
      fbar.value = inp.value;
      updateFormulaHintAndAc(inp, inp.value);
    });
    inp.addEventListener('blur', () => {
      setTimeout(hideAutocomplete, 160);
      commitCellValue(r, c, inp.value);
      recalcSheetDisplay();
    });
    inp.addEventListener('keydown', (e) => {
      if (handleAcKeydown(e, inp)) return;
      if (e.key === 'Enter') {
        e.preventDefault();
        commitCellValue(r, c, inp.value);
        recalcSheetDisplay();
        focusSheetCell(Math.min(state.sheetData.length - 1, r + 1), c);
      } else if (e.key === 'Tab') {
        e.preventDefault();
        commitCellValue(r, c, inp.value);
        recalcSheetDisplay();
        const cols = state.sheetData[0].length;
        const nc = e.shiftKey ? Math.max(0, c - 1) : Math.min(cols - 1, c + 1);
        focusSheetCell(r, nc);
      } else if (e.key === 'Escape') {
        inp.value = state.sheetData[r]?.[c] ?? '';
        fbar.value = inp.value;
        hideAutocomplete();
      } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === 'v') {
        e.preventDefault(); pasteTransposedToSelection();
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') {
        e.preventDefault(); sheetUndo();
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') {
        e.preventDefault(); sheetRedo();
      }
    });
  });

  fbar.addEventListener('input', () => {
    const { r, c } = state.sheetMeta.active;
    const cellInp = root.querySelector(`.sheet-cell-input[data-r="${r}"][data-c="${c}"]`);
    if (cellInp) cellInp.value = fbar.value;
    updateFormulaHintAndAc(fbar, fbar.value);
  });
  fbar.addEventListener('keydown', (e) => {
    if (handleAcKeydown(e, fbar)) return;
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === 'v') {
      e.preventDefault();
      pasteTransposedToSelection();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const { r, c } = state.sheetMeta.active;
      commitCellValue(r, c, fbar.value);
      recalcSheetDisplay();
      focusSheetCell(Math.min(state.sheetData.length - 1, r + 1), c);
    }
  });
  fbar.addEventListener('blur', () => setTimeout(hideAutocomplete, 160));
}

function setCellSelection(r1, c1, r2, c2, mode) {
  state.sheetMeta.selection = { r1, c1, r2, c2, mode };
  state.sheetMeta.active = { r: r1, c1: c1, c: c1 };
  const addr = document.getElementById('sheetActiveAddr');
  if (addr) addr.textContent = selectionLabel();
  updateActiveHighlights();
}
function selectRowsRange(r1, r2) {
  const cols = state.sheetData[0]?.length || 8;
  setCellSelection(r1, 0, r2, cols - 1, 'row');
}
function selectColsRange(c1, c2) {
  const rows = state.sheetData.length;
  setCellSelection(0, c1, rows - 1, c2, 'col');
}
function selectEntireSheet() {
  const rows = state.sheetData.length, cols = state.sheetData[0]?.length || 8;
  setCellSelection(0, 0, rows - 1, cols - 1, 'cell');
  document.getElementById('sheetEditorRoot')?.focus();
}

function updateActiveHighlights() {
  const root = document.getElementById('sheetEditorRoot');
  if (!root) return;
  const active = state.sheetMeta.active || { r: 0, c: 0 };
  const sel = getNormalizedSelection();
  const multi = sel.minR !== sel.maxR || sel.minC !== sel.maxC;

  root.querySelectorAll('td.cell-selected, td.cell-in-range').forEach(td => {
    td.classList.remove('cell-selected', 'cell-in-range');
  });
  root.querySelectorAll('th.hdr-active').forEach(th => th.classList.remove('hdr-active'));

  root.querySelectorAll('.sheet-cell-input').forEach(inp => {
    const rr = Number(inp.dataset.r), cc = Number(inp.dataset.c);
    if (rr === active.r && cc === active.c) inp.parentElement.classList.add('cell-selected');
    if (multi && rr >= sel.minR && rr <= sel.maxR && cc >= sel.minC && cc <= sel.maxC) {
      inp.parentElement.classList.add('cell-in-range');
    }
  });
  for (let c = sel.minC; c <= sel.maxC; c++) {
    root.querySelector(`.sheet-col-hdr[data-c="${c}"]`)?.classList.add('hdr-active');
  }
  for (let r = sel.minR; r <= sel.maxR; r++) {
    root.querySelector(`.sheet-row-hdr[data-r="${r}"]`)?.classList.add('hdr-active');
  }
}

function focusSheetCell(r, c) {
  const inp = document.querySelector(`#sheetEditorRoot .sheet-cell-input[data-r="${r}"][data-c="${c}"]`);
  if (inp) inp.focus();
}

function commitCellValue(r, c, val) {
  const prev = state.sheetData[r]?.[c] ?? '';
  if (prev !== val) {
    pushSheetUndo();
    state.sheetData[r][c] = val;
  }
}

function recalcSheetDisplay() {
  return calculateSheet(refreshSheetCells);
}
function refreshSheetCells() {
  if (!state.sheetData) return;
  document.querySelectorAll('#sheetEditorRoot .sheet-cell-input').forEach(inp => {
    if (document.activeElement === inp) return;
    const r = Number(inp.dataset.r), c = Number(inp.dataset.c);
    const disp = evalSheetCellDisplay(r, c, state.sheetData, state.sheetMeta.styles);
    inp.value = disp;
    inp.style.color = (typeof disp === 'string' && disp.startsWith('#')) ? '#ffa198' : '';
    const st = state.sheetMeta.styles[cellCoord(r, c)] || {};
    if (!st.align) {
      inp.style.textAlign = typeof evalCellRaw(r, c, state.sheetData, new Set()) === 'number' ? 'right' : 'left';
    }
  });
  const cw = document.getElementById('sheetChartsWrap');
  if (cw) cw.innerHTML = renderSheetChartsHtml();
}

// ============================================================================
// Formula Autocomplete Popup & Active Function Signature
// ============================================================================

function updateFormulaHintAndAc(inputEl, val) {
  const hintEl = document.getElementById('sheetFnHint');
  if (!val || !val.trim().startsWith('=')) {
    if (hintEl) hintEl.textContent = '';
    hideAutocomplete();
    return;
  }
  const cursor = inputEl.selectionStart ?? val.length;
  const before = val.slice(0, cursor);

  // Show signature hint if inside FUNC(...)
  const openFn = before.match(/([A-Za-z]+)\([^()]*$/);
  if (openFn && hintEl) {
    const fnInfo = SHEET_FUNCTIONS.find(f => f.name === openFn[1].toUpperCase());
    hintEl.textContent = fnInfo ? `${fnInfo.sig} — ${fnInfo.desc}` : '';
  } else if (hintEl) {
    hintEl.textContent = '';
  }

  // Match identifier currently being typed after = or operator/comma/paren
  const tok = before.match(/(?:^=|[+\-*/^&,(=<>])\s*([A-Za-z]+)$/);
  if (!tok) { hideAutocomplete(); return; }
  const prefix = tok[1].toUpperCase();
  const matches = SHEET_FUNCTIONS.filter(f => f.name.startsWith(prefix)).slice(0, 8);
  if (!matches.length) { hideAutocomplete(); return; }

  state.sheetMeta.acMatches = matches;
  state.sheetMeta.acIdx = 0;
  state.sheetMeta.acInput = inputEl;
  state.sheetMeta.acPrefixLen = tok[1].length;
  showAutocompletePopup(inputEl, matches);
}

function showAutocompletePopup(anchorEl, matches) {
  let pop = document.getElementById('sheetAcPopup');
  if (!pop) {
    pop = document.createElement('div');
    pop.id = 'sheetAcPopup';
    pop.className = 'sheet-ac-popup';
    document.body.appendChild(pop);
  }
  const rect = anchorEl.getBoundingClientRect();
  pop.style.left = `${Math.min(rect.left, window.innerWidth - 340)}px`;
  pop.style.top = `${rect.bottom + 3}px`;
  pop.style.display = 'block';
  pop.innerHTML = matches.map((f, idx) => `
    <div class="sheet-ac-item ${idx === state.sheetMeta.acIdx ? 'active' : ''}"
      data-ui-mousedown="[&quot;uiAcceptSheetAc&quot;,${idx}]">
      <div class="row u-row-between">
        <b class="mono u-accent">${esc(f.name)}</b>
        <span class="mono muted u-fs-11">${esc(f.sig)}</span>
      </div>
      <div class="muted u-fs-11-5">${esc(f.desc)}</div>
    </div>`).join('');
}

function hideAutocomplete() {
  const pop = document.getElementById('sheetAcPopup');
  if (pop) pop.style.display = 'none';
  if (state.sheetMeta) state.sheetMeta.acMatches = [];
}

function handleAcKeydown(e, inputEl) {
  const matches = state.sheetMeta?.acMatches || [];
  if (!matches.length) return false;
  if (e.key === 'ArrowDown') {
    e.preventDefault();
    state.sheetMeta.acIdx = (state.sheetMeta.acIdx + 1) % matches.length;
    showAutocompletePopup(inputEl, matches);
    return true;
  }
  if (e.key === 'ArrowUp') {
    e.preventDefault();
    state.sheetMeta.acIdx = (state.sheetMeta.acIdx - 1 + matches.length) % matches.length;
    showAutocompletePopup(inputEl, matches);
    return true;
  }
  if (e.key === 'Tab' || e.key === 'Enter') {
    e.preventDefault();
    acceptSheetAc(state.sheetMeta.acIdx);
    return true;
  }
  if (e.key === 'Escape') {
    hideAutocomplete();
    return true;
  }
  return false;
}

function acceptSheetAc(idx) {
  const st = state.sheetMeta;
  const fn = st.acMatches[idx];
  const inp = st.acInput;
  if (!fn || !inp) return;
  const cur = inp.selectionStart ?? inp.value.length;
  const insert = fn.name + '(';
  const start = cur - st.acPrefixLen;
  inp.value = inp.value.slice(0, start) + insert + inp.value.slice(cur);
  const newPos = start + insert.length;
  inp.focus();
  inp.setSelectionRange(newPos, newPos);
  const fbar = document.getElementById('sheetFormulaBar');
  if (fbar && inp !== fbar) fbar.value = inp.value;
  const hintEl = document.getElementById('sheetFnHint');
  if (hintEl) hintEl.textContent = `${fn.sig} — ${fn.desc}`;
  hideAutocomplete();
}

// ============================================================================
// Resizable Columns (Drag + Double-Click AutoFit)
// ============================================================================

function startColResize(ev, colIdx) {
  ev.preventDefault();
  ev.stopPropagation();
  const startX = ev.clientX;
  const startW = state.sheetMeta.colWidths[colIdx] || 110;
  const onMove = (me) => {
    const w = Math.max(48, Math.min(520, startW + (me.clientX - startX)));
    state.sheetMeta.colWidths[colIdx] = Math.round(w);
    const hdr = document.querySelector(`#sheetEditorRoot .sheet-col-hdr[data-c="${colIdx}"]`);
    if (hdr) { hdr.style.width = w + 'px'; hdr.style.minWidth = w + 'px'; }
    document.querySelectorAll(`#sheetEditorRoot .sheet-cell-input[data-c="${colIdx}"]`).forEach(inp => {
      inp.style.width = w + 'px'; inp.style.minWidth = w + 'px';
      inp.parentElement.style.width = w + 'px'; inp.parentElement.style.minWidth = w + 'px';
    });
  };
  const onUp = () => {
    window.removeEventListener('mousemove', onMove);
    window.removeEventListener('mouseup', onUp);
  };
  window.addEventListener('mousemove', onMove);
  window.addEventListener('mouseup', onUp);
}

function autoFitColumn(colIdx) {
  let maxLen = 4;
  for (let r = 0; r < state.sheetData.length; r++) {
    const disp = evalSheetCellDisplay(r, colIdx, state.sheetData, state.sheetMeta.styles);
    maxLen = Math.max(maxLen, String(disp).length);
  }
  state.sheetMeta.colWidths[colIdx] = Math.max(68, Math.min(420, maxLen * 8 + 24));
  render();
}

// ============================================================================
// Context Menu (Right-Click Row / Column / Cell -> Insert Before/After, Sort, Delete)
// ============================================================================

function closeSheetContextMenu() {
  const m = document.getElementById('sheetCtxMenu');
  if (m) m.style.display = 'none';
}
document.addEventListener('click', closeSheetContextMenu);

function openSheetContextMenu(ev, kind, idx1, idx2 = 0) {
  ev.preventDefault();
  ev.stopPropagation();
  let menu = document.getElementById('sheetCtxMenu');
  if (!menu) {
    menu = document.createElement('div');
    menu.id = 'sheetCtxMenu';
    menu.className = 'sheet-ctx-menu';
    document.body.appendChild(menu);
  }
  let items = '';
  const sel = getNormalizedSelection();
  if (kind === 'row') {
    const rStart = (sel.mode === 'row' && idx1 >= sel.minR && idx1 <= sel.maxR) ? sel.minR : idx1;
    const rEnd = (sel.mode === 'row' && idx1 >= sel.minR && idx1 <= sel.maxR) ? sel.maxR : idx1;
    const cnt = rEnd - rStart + 1;
    const lbl = cnt > 1 ? `Rows ${rStart + 1}–${rEnd + 1} (${cnt})` : `Row ${rStart + 1}`;
    items = `
      <div class="ctx-hdr">${lbl}</div>
      <div class="ctx-item" data-ui-click="[&quot;insertRowsAt&quot;,${rStart},${cnt}]">Insert ${cnt} row(s) above</div>
      <div class="ctx-item" data-ui-click="[&quot;insertRowsAt&quot;,${rEnd + 1},${cnt}]">Insert ${cnt} row(s) below</div>
      <div class="ctx-item" data-ui-click="[&quot;duplicateRowAt&quot;,${rStart}]">Duplicate row ${rStart + 1}</div>
      <div class="ctx-item" data-ui-click="[&quot;clearRowsRange&quot;,${rStart},${rEnd}]">Clear ${cnt > 1 ? 'selected rows' : 'row'}</div>
      <div class="ctx-item danger" data-ui-click="[&quot;deleteRowsRange&quot;,${rStart},${rEnd}]">Delete ${cnt > 1 ? cnt + ' rows' : 'row'}</div>`;
  } else if (kind === 'col') {
    const cStart = (sel.mode === 'col' && idx1 >= sel.minC && idx1 <= sel.maxC) ? sel.minC : idx1;
    const cEnd = (sel.mode === 'col' && idx1 >= sel.minC && idx1 <= sel.maxC) ? sel.maxC : idx1;
    const cnt = cEnd - cStart + 1;
    const lbl = cnt > 1 ? `Columns ${colIndexToLabel(cStart)}–${colIndexToLabel(cEnd)} (${cnt})` : `Column ${colIndexToLabel(cStart)}`;
    items = `
      <div class="ctx-hdr">${lbl}</div>
      <div class="ctx-item" data-ui-click="[&quot;insertColsAt&quot;,${cStart},${cnt}]">Insert ${cnt} col(s) left</div>
      <div class="ctx-item" data-ui-click="[&quot;insertColsAt&quot;,${cEnd + 1},${cnt}]">Insert ${cnt} col(s) right</div>
      <div class="ctx-item" data-ui-click="[&quot;autoFitColumn&quot;,${idx1}]">Auto-fit width (${colIndexToLabel(idx1)})</div>
      <div class="ctx-item" data-ui-click="[&quot;sortSheetByCol&quot;,${idx1},true,true]">Sort A → Z (keep row 1)</div>
      <div class="ctx-item" data-ui-click="[&quot;sortSheetByCol&quot;,${idx1},false,true]">Sort Z → A (keep row 1)</div>
      <div class="ctx-item" data-ui-click="[&quot;clearColsRange&quot;,${cStart},${cEnd}]">Clear ${cnt > 1 ? 'selected cols' : 'column'}</div>
      <div class="ctx-item danger" data-ui-click="[&quot;deleteColsRange&quot;,${cStart},${cEnd}]">Delete ${cnt > 1 ? cnt + ' columns' : 'column ' + colIndexToLabel(cStart)}</div>`;
  } else {
    items = `
      <div class="ctx-hdr">Selection ${selectionLabel()}</div>
      <div class="ctx-item" data-ui-click="[&quot;copySelectedCells&quot;]">Copy selection</div>
      <div class="ctx-item" data-ui-click="[&quot;cutSelectedCells&quot;]">Cut selection</div>
      <div class="ctx-item" data-ui-click="[&quot;pasteToSelection&quot;]">Paste</div>
      <div class="ctx-item" data-ui-click="[&quot;pasteTransposedToSelection&quot;]">Paste transposed</div>
      <div class="ctx-item" data-ui-click="[&quot;clearSelectedCells&quot;]">Clear selected cells</div>
      <hr/>
      <div class="ctx-item" data-ui-click="[&quot;insertRowsAt&quot;,${idx1},1]">Insert row above</div>
      <div class="ctx-item" data-ui-click="[&quot;insertRowsAt&quot;,${idx1 + 1},1]">Insert row below</div>
      <div class="ctx-item" data-ui-click="[&quot;insertColsAt&quot;,${idx2},1]">Insert column left</div>
      <div class="ctx-item" data-ui-click="[&quot;insertColsAt&quot;,${idx2 + 1},1]">Insert column right</div>`;
  }
  menu.innerHTML = items;
  menu.style.display = 'block';
  const rect = menu.getBoundingClientRect();
  const left = Math.max(8, Math.min(ev.clientX, window.innerWidth - rect.width - 8));
  const top = Math.max(8, Math.min(ev.clientY, window.innerHeight - rect.height - 8));
  menu.style.left = `${left}px`;
  menu.style.top = `${top}px`;
}

function insertRowsAt(atIdx, count = 1) {
  pushSheetUndo();
  const cols = state.sheetData[0]?.length || 8;
  state.sheetData = shiftFormulaRefs(state.sheetData, 'row', atIdx, count);
  const blanks = Array.from({ length: count }, () => Array(cols).fill(''));
  state.sheetData.splice(atIdx, 0, ...blanks);
  state.sheetMeta.styles = shiftStylesMap(state.sheetMeta.styles, 'row', atIdx, count);
  render();
}
function duplicateRowAt(idx) {
  pushSheetUndo();
  state.sheetData.splice(idx + 1, 0, state.sheetData[idx].slice());
  render();
}
function clearRowsRange(r1, r2) {
  pushSheetUndo();
  for (let r = r1; r <= r2; r++) state.sheetData[r] = state.sheetData[r].map(() => '');
  render();
}
function deleteRowsRange(r1, r2) {
  const count = r2 - r1 + 1;
  if (state.sheetData.length - count < 1) return toast('Cannot delete all rows', true);
  pushSheetUndo();
  state.sheetData.splice(r1, count);
  state.sheetData = shiftFormulaRefs(state.sheetData, 'row', r1 + count, -count);
  for (let i = 0; i < count; i++) state.sheetMeta.styles = shiftStylesMap(state.sheetMeta.styles, 'row', r1, -1);
  state.sheetMeta.selection = { r1: Math.min(r1, state.sheetData.length - 1), c1: 0, r2: Math.min(r1, state.sheetData.length - 1), c2: 0, mode: 'cell' };
  render();
}

function insertColsAt(atIdx, count = 1) {
  pushSheetUndo();
  state.sheetData = shiftFormulaRefs(state.sheetData, 'col', atIdx, count);
  for (const row of state.sheetData) row.splice(atIdx, 0, ...Array(count).fill(''));
  const nextW = {};
  for (const [k, v] of Object.entries(state.sheetMeta.colWidths || {})) {
    const ci = Number(k);
    nextW[ci >= atIdx ? ci + count : ci] = v;
  }
  state.sheetMeta.colWidths = nextW;
  state.sheetMeta.styles = shiftStylesMap(state.sheetMeta.styles, 'col', atIdx, count);
  render();
}
function clearColsRange(c1, c2) {
  pushSheetUndo();
  for (let r = 0; r < state.sheetData.length; r++) {
    for (let c = c1; c <= c2; c++) state.sheetData[r][c] = '';
  }
  render();
}
function deleteColsRange(c1, c2) {
  const count = c2 - c1 + 1;
  if ((state.sheetData[0]?.length || 0) - count < 1) return toast('Cannot delete all columns', true);
  pushSheetUndo();
  for (const row of state.sheetData) row.splice(c1, count);
  state.sheetData = shiftFormulaRefs(state.sheetData, 'col', c1 + count, -count);
  const nextW = {};
  for (const [k, v] of Object.entries(state.sheetMeta.colWidths || {})) {
    const ci = Number(k);
    if (ci >= c1 && ci <= c2) continue;
    nextW[ci > c2 ? ci - count : ci] = v;
  }
  state.sheetMeta.colWidths = nextW;
  for (let i = 0; i < count; i++) state.sheetMeta.styles = shiftStylesMap(state.sheetMeta.styles, 'col', c1, -1);
  state.sheetMeta.selection = { r1: 0, c1: Math.min(c1, state.sheetData[0].length - 1), r2: 0, c2: Math.min(c1, state.sheetData[0].length - 1), mode: 'cell' };
  render();
}

function sortSheetByCol(colIdx, asc, keepHeader) {
  pushSheetUndo();
  const start = keepHeader ? 1 : 0;
  const header = state.sheetData.slice(0, start);
  const indexed = state.sheetData.slice(start).map((row, i) => ({
    row,
    val: evalCellRaw(start + i, colIdx, state.sheetData, new Set()),
    empty: row.every(c => String(c ?? '').trim() === ''),
  }));
  indexed.sort((a, b) => {
    if (a.empty !== b.empty) return a.empty ? 1 : -1;
    let cmp = 0;
    if (typeof a.val === 'number' && typeof b.val === 'number') cmp = a.val - b.val;
    else cmp = String(a.val ?? '').localeCompare(String(b.val ?? ''), undefined, { numeric: true });
    return asc ? cmp : -cmp;
  });
  state.sheetData = [...header, ...indexed.map(x => x.row)];
  render();
  toast(`Sorted column ${colIndexToLabel(colIdx)} ${asc ? 'A → Z' : 'Z → A'}`);
}

function toggleCellStyle(prop) {
  const { minR, maxR, minC, maxC } = getNormalizedSelection();
  const firstCoord = cellCoord(minR, minC);
  const nextVal = !(state.sheetMeta.styles[firstCoord]?.[prop]);
  pushSheetUndo();
  for (let r = minR; r <= maxR; r++) {
    for (let c = minC; c <= maxC; c++) {
      const coord = cellCoord(r, c);
      state.sheetMeta.styles[coord] = { ...(state.sheetMeta.styles[coord] || {}), [prop]: nextVal };
    }
  }
  render();
}
function setCellStyle(prop, val) {
  const { minR, maxR, minC, maxC } = getNormalizedSelection();
  pushSheetUndo();
  for (let r = minR; r <= maxR; r++) {
    for (let c = minC; c <= maxC; c++) {
      const coord = cellCoord(r, c);
      state.sheetMeta.styles[coord] = { ...(state.sheetMeta.styles[coord] || {}), [prop]: val };
    }
  }
  render();
}
function matrixToTsv(mat) {
  return (mat || []).map(row => row.join('\t')).join('\n');
}

function normalizeClipboardText(txt) {
  return String(txt ?? '').replace(/\r\n/g, '\n').replace(/\r/g, '\n').replace(/\n$/, '');
}

function clipboardTextsMatch(a, b) {
  return normalizeClipboardText(a) === normalizeClipboardText(b);
}

function parseCsvClipboard(text) {
  const rows = [];
  let row = [], cur = '', inQuotes = false;
  const s = normalizeClipboardText(text);
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (inQuotes) {
      if (ch === '"' && s[i + 1] === '"') { cur += '"'; i++; }
      else if (ch === '"') inQuotes = false;
      else cur += ch;
    } else if (ch === '"') inQuotes = true;
    else if (ch === ',') { row.push(cur); cur = ''; }
    else if (ch === '\n') { row.push(cur); rows.push(row); row = []; cur = ''; }
    else cur += ch;
  }
  if (cur.length > 0 || row.length > 0 || !rows.length) { row.push(cur); rows.push(row); }
  return rows;
}

function looksLikeCsvTable(text) {
  const s = normalizeClipboardText(text);
  if (!s || s.includes('\t') || !s.includes(',')) return false;
  const lines = s.split('\n').filter(line => line.length);
  if (!lines.length) return false;
  const counts = lines.map(line => parseCsvClipboard(line)[0]?.length || 1);
  return counts.every(n => n === counts[0]) && counts[0] > 1;
}

function parseClipboardTable(txt) {
  const s = normalizeClipboardText(txt);
  if (!s) return [];
  if (s.includes('\t')) return s.split('\n').map(line => line.split('\t'));
  if (looksLikeCsvTable(s)) return parseCsvClipboard(s);
  return s.split('\n').map(line => [line]);
}

function padMatrix(mat, fill = '') {
  const cols = Math.max(0, ...(mat || []).map(row => row.length));
  return (mat || []).map(row => {
    const next = row.slice();
    while (next.length < cols) next.push(fill);
    return next;
  });
}

function transposeMatrix(mat, fill = '') {
  const src = padMatrix(mat, fill);
  if (!src.length) return [];
  const rows = src.length, cols = src[0].length;
  const out = Array.from({ length: cols }, () => Array(rows).fill(fill));
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) out[c][r] = src[r][c];
  }
  return out;
}

function formatPastedCellRef(r, c, absC, absR) {
  if (r < 0 || c < 0) return '#REF!';
  return `${absC ? '$' : ''}${colIndexToLabel(c)}${absR ? '$' : ''}${r + 1}`;
}

function moveFormulaRefs(formula, srcR, srcC, dstR, dstC, transpose) {
  if (!String(formula).trim().startsWith('=')) return formula;
  function move(ref) {
    const {r,c,absR,absC} = parseCellRef(ref);
    return formatPastedCellRef(absR ? r : dstR + (transpose ? c-srcC : r-srcR),
      absC ? c : dstC + (transpose ? r-srcR : c-srcC), absC, absR);
  }
  return formula.replace(sheetRefPattern,(full,name,a,b)=>a ?
    (name ? name+'!' : '')+move(a)+(b ? ':'+move(b) : '') : full);
}

function adjustFormulaForTranspose(formula, srcR, srcC, dstR, dstC) {
  return moveFormulaRefs(formula,srcR,srcC,dstR,dstC,true);
}

function snapshotSelectionClipboard() {
  const { minR, maxR, minC, maxC } = getNormalizedSelection();
  const matrix = [];
  const styles = [];
  for (let r = minR; r <= maxR; r++) {
    const row = [];
    const styleRow = [];
    for (let c = minC; c <= maxC; c++) {
      row.push(state.sheetData[r]?.[c] ?? '');
      const st = state.sheetMeta.styles[cellCoord(r, c)];
      styleRow.push(st ? { ...st } : null);
    }
    matrix.push(row);
    styles.push(styleRow);
  }
  return {
    matrix,
    styles,
    originR: minR,
    originC: minC,
    tsv: matrixToTsv(matrix),
  };
}

async function readSheetClipboard() {
  const st = state.sheetMeta;
  const internal = st?.clipboardPayload
    || (st?.clipboardMatrix ? {
      matrix: st.clipboardMatrix,
      styles: null,
      originR: null,
      originC: null,
      tsv: matrixToTsv(st.clipboardMatrix),
    } : null);
  let externalText = null;
  let readOk = false;
  if (navigator.clipboard?.readText) {
    try {
      externalText = await navigator.clipboard.readText();
      readOk = true;
    } catch (_) {}
  }
  if (internal && (!readOk || clipboardTextsMatch(externalText, internal.tsv || matrixToTsv(internal.matrix)))) {
    return { ...internal, external: false };
  }
  if (externalText) {
    const matrix = parseClipboardTable(externalText);
    if (matrix.length) {
      return { matrix, styles: null, originR: null, originC: null, tsv: normalizeClipboardText(externalText), external: true };
    }
  }
  if (internal) return { ...internal, external: false };
  return null;
}

function ensureSheetSize(neededRows, neededCols) {
  if (!state.sheetData.length) state.sheetData.push([]);
  if (!state.sheetData[0].length) {
    for (const row of state.sheetData) row.push('');
  }
  while (state.sheetData[0].length < neededCols) {
    for (const row of state.sheetData) row.push('');
  }
  while (state.sheetData.length < neededRows) {
    state.sheetData.push(Array(state.sheetData[0].length).fill(''));
  }
}

function applyMatrixPaste(mat, destR, destC, styleMat, transformCell, updateSelection) {
  if (!mat || !mat.length) return { rows: 0, cols: 0 };
  const rows = mat.length;
  const cols = Math.max(0, ...mat.map(row => row.length));
  ensureSheetSize(destR + rows, destC + cols);
  for (let dr = 0; dr < rows; dr++) {
    const row = mat[dr] || [];
    for (let dc = 0; dc < row.length; dc++) {
      let val = row[dc];
      if (transformCell) val = transformCell(val, dr, dc);
      state.sheetData[destR + dr][destC + dc] = val;
      if (styleMat) {
        const coord = cellCoord(destR + dr, destC + dc);
        const st = styleMat[dr]?.[dc];
        if (st && Object.keys(st).length) state.sheetMeta.styles[coord] = { ...st };
        else delete state.sheetMeta.styles[coord];
      }
    }
  }
  if (updateSelection) {
    state.sheetMeta.selection = {
      r1: destR, c1: destC, r2: destR + rows - 1, c2: destC + Math.max(cols, 1) - 1, mode: 'cell',
    };
    state.sheetMeta.active = { r: destR, c: destC };
  }
  return { rows, cols };
}

function copySelectedCells() {
  const payload = snapshotSelectionClipboard();
  state.sheetMeta.clipboardMatrix = payload.matrix;
  state.sheetMeta.clipboardPayload = payload;
  navigator.clipboard?.writeText(payload.tsv).catch(() => {});
  toast(`Copied ${selectionLabel()}`);
}
function cutSelectedCells() {
  copySelectedCells();
  clearSelectedCells();
}
async function pasteToSelection() {
  const clip = await readSheetClipboard();
  if (!clip || !clip.matrix?.length) return toast('Nothing to paste', true);
  const { minR, minC } = getNormalizedSelection();
  pushSheetUndo();
  applyMatrixPaste(clip.matrix, minR, minC, clip.external ? null : clip.styles, null, false);
  render();
}
async function pasteTransposedToSelection() {
  const clip = await readSheetClipboard();
  if (!clip || !clip.matrix?.length) return toast('Nothing to paste', true);
  const src = padMatrix(clip.matrix, '');
  const tMat = transposeMatrix(src, '');
  const tStyles = (!clip.external && clip.styles) ? transposeMatrix(padMatrix(clip.styles, null), null) : null;
  const { minR, minC } = getNormalizedSelection();
  pushSheetUndo();
  applyMatrixPaste(tMat, minR, minC, tStyles, (val, dr, dc) => {
    if (clip.originR == null || clip.originC == null) return val;
    const srcR = clip.originR + dc;
    const srcC = clip.originC + dr;
    return adjustFormulaForTranspose(val, srcR, srcC, minR + dr, minC + dc);
  }, true);
  render();
  toast(`Pasted transposed ${selectionLabel()}`);
}
function clearSelectedCells() {
  const { minR, maxR, minC, maxC } = getNormalizedSelection();
  pushSheetUndo();
  for (let r = minR; r <= maxR; r++) {
    for (let c = minC; c <= maxC; c++) {
      if (state.sheetData[r]) state.sheetData[r][c] = '';
    }
  }
  render();
}

function sheetAutoFill() {
  const {minR,minC,maxR,maxC} = getNormalizedSelection();
  const formula = state.sheetData[minR][minC];
  if (!String(formula).startsWith('=')) return;
  pushSheetUndo();
  for (let r=minR;r<=maxR;r++) {
    for (let c=minC;c<=maxC;c++) {
      state.sheetData[r][c] = moveFormulaRefs(formula,minR,minC,r,c,false);
    }
  }
  render();
}

function openSheetFindReplaceModal() {
  openModal(`
    <h3>Find &amp; Replace in Spreadsheet</h3>
    <label class="field-label">Find</label><input id="sfrFind" placeholder="Text or formula fragment" autofocus />
    <label class="field-label">Replace with</label><input id="sfrRepl" placeholder="Replacement" />
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;runSheetFindReplace&quot;]">Replace All</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}
function runSheetFindReplace() {
  const find = document.getElementById('sfrFind').value;
  const repl = document.getElementById('sfrRepl').value;
  if (!find) return;
  pushSheetUndo();
  let count = 0;
  for (let r = 0; r < state.sheetData.length; r++) {
    for (let c = 0; c < state.sheetData[r].length; c++) {
      const s = String(state.sheetData[r][c] ?? '');
      if (s.includes(find)) {
        state.sheetData[r][c] = s.split(find).join(repl);
        count++;
      }
    }
  }
  closeModal(); render(); toast(`Replaced ${count} cell(s)`);
}

// ============================================================================
// Basic SVG Charts (Bar, Line, Pie, X-Y Scatter)
// ============================================================================

const CHART_PALETTE = ['#3b82f6', '#2ea043', '#f59e0b', '#ec4899', '#8b5cf6', '#06b6d4', '#ef4444'];

function readRange1D(rangeStr) {
  const s = String(rangeStr || '').trim();
  const parts = s.split(':');
  const a = parseCellRef(parts[0]);
  const b = parts[1] ? parseCellRef(parts[1]) : a;
  if (!a || !b) return [];
  const r1 = Math.min(a.r, b.r), r2 = Math.max(a.r, b.r);
  const c1 = Math.min(a.c, b.c), c2 = Math.max(a.c, b.c);
  if (r1<0 || !Number.isSafeInteger(r2) || (r2-r1+1)*(c2-c1+1)>50000) return [];
  const vals = [];
  for (let r = r1; r <= r2; r++) {
    for (let c = c1; c <= c2; c++) {
      vals.push(evalCellRaw(r, c, state.sheetData, new Set()));
    }
  }
  return vals;
}

function openAddChartModal() {
  const sel = getNormalizedSelection();
  let defLabels = 'A2:A4', defX = 'B2:B4', defY = 'C2:C4';
  if (sel.maxC > sel.minC && sel.maxR > sel.minR) {
    defLabels = `${cellCoord(sel.minR, sel.minC)}:${cellCoord(sel.maxR, sel.minC)}`;
    defX = sel.maxC - sel.minC >= 2
      ? `${cellCoord(sel.minR, sel.minC + 1)}:${cellCoord(sel.maxR, sel.minC + 1)}`
      : defLabels;
    defY = `${cellCoord(sel.minR, sel.maxC)}:${cellCoord(sel.maxR, sel.maxC)}`;
  }
  const ranges = sel.maxC>sel.minC && sel.maxR>sel.minR
    ? Array.from({length:sel.maxC-sel.minC},(_,i)=>cellCoord(sel.minR,sel.minC+i+1)+':'+cellCoord(sel.maxR,sel.minC+i+1))
    : [defY];
  openModal(`
    <h3>Add Spreadsheet Chart</h3>
    <label class="field-label">Chart Title</label>
    <input id="chTitle" placeholder="Sales Overview" autofocus />
    <label class="field-label">Chart Type</label>
    <select id="chType" data-ui-change="[&quot;updateChartModalFields&quot;]">
      <option value="bar">Bar Chart</option>
      <option value="line">Line Chart</option>
      <option value="pie">Pie Chart</option>
      <option value="xy">X-Y Scatter Chart</option>
    </select>
    <div id="chRangeStd" class="split">
      <div><label class="field-label">Labels Range</label><input id="chLabels" value="${esc(defLabels)}" placeholder="A2:A5" /></div>
      <div><label class="field-label" id="chValsLbl">Values Range(s)</label><input id="chVals" value="${esc(ranges.join(', '))}" placeholder="D2:D5 or B2:B5, D2:D5" /></div>
    </div>
    <div id="lineOptions" hidden>
      <label class="field-label">Series names, separated by commas (optional)</label>
      <input id="lineNames" placeholder="Revenue, Costs" />
      <button class="sm" data-ui-click="[&quot;addLineSeries&quot;]">+ Add series</button>
    </div>
    <div id="chRangeXy"  class="u-hidden-block">
      <div class="split">
        <div><label class="field-label">Labels Range (optional)</label><input id="chXyLabels" value="${esc(defLabels)}" placeholder="A2:A5" /></div>
        <div><label class="field-label">X Range</label><input id="chXyX" value="${esc(defX)}" placeholder="B2:B5" /></div>
      </div>
      <label class="field-label">Y Range</label>
      <input id="chXyY" value="${esc(defY)}" placeholder="C2:C5" />
    </div>
    <div class="row u-mt-14">
      <button class="primary" data-ui-click="[&quot;submitAddChart&quot;]">Create Chart</button>
      <button data-ui-click="[&quot;closeModal&quot;]">Cancel</button>
    </div>`);
}

function addLineSeries() {
  const field = document.getElementById('chVals');
  const last = field.value.split(',').pop().trim().split(':').map(parseCellRef);
  if (last.some(r=>!r)) return toast('Enter a range first',true);
  const start = field.value.length+2;
  field.value += ', '+last.map(ref=>cellCoord(ref.r,ref.c+1)).join(':');
  field.focus();
  field.setSelectionRange(start,field.value.length);
}

function updateChartModalFields() {
  const t = document.getElementById('chType')?.value;
  const std = document.getElementById('chRangeStd');
  const xy = document.getElementById('chRangeXy');
  const vLbl = document.getElementById('chValsLbl');
  const vInp = document.getElementById('chVals');
  if (!std || !xy) return;
  document.getElementById('lineOptions').hidden = t!=='line';
  if (t === 'xy') {
    std.style.display = 'none';
    xy.style.display = 'block';
  } else {
    std.style.display = 'grid';
    xy.style.display = 'none';
    if (vLbl) vLbl.textContent = t === 'pie' ? 'Values Range' : 'Values Range(s)';
    if (vInp) vInp.placeholder = t === 'pie' ? 'D2:D5' : 'D2:D5 or B2:B5, D2:D5';
  }
}

function submitAddChart() {
  const title = document.getElementById('chTitle').value.trim() || 'Chart';
  const type = document.getElementById('chType').value;
  if (type === 'xy') {
    const labelRange = document.getElementById('chXyLabels').value.trim();
    const xRange = document.getElementById('chXyX').value.trim();
    const yRange = document.getElementById('chXyY').value.trim();
    if (!xRange || !yRange) return toast('Enter both X Range and Y Range', true);
    pushSheetUndo();
    state.sheetMeta.charts = state.sheetMeta.charts || [];
    state.sheetMeta.charts.push({ id: String(Date.now()), title, type, labelRange, xRange, yRanges: [yRange] });
  } else {
    const xRange = document.getElementById('chLabels').value.trim();
    const yRanges = document.getElementById('chVals').value.split(',').map(s => s.trim()).filter(Boolean);
    if (type==='pie') yRanges.splice(1);
    if (type==='line') {
      const n = readRange1D(xRange).length;
      if (!n || yRanges.some(yr=>readRange1D(yr).length!==n))
        return toast('Each line needs one value per label',true);
    }
    if (!xRange || !yRanges.length) return toast('Enter Labels and Values ranges', true);
    pushSheetUndo();
    state.sheetMeta.charts = state.sheetMeta.charts || [];
    state.sheetMeta.charts.push({ id: String(Date.now()), title, type, xRange, yRanges,
      names:type==='line' ? document.getElementById('lineNames').value.split(',').map(s=>s.trim()) : [] });
  }
  closeModal();
  render();
  toast('Chart added');
}

function deleteSheetChart(idx) {
  pushSheetUndo();
  state.sheetMeta.charts.splice(idx, 1);
  render();
}

function renderSheetChartsHtml() {
  const charts = state.sheetMeta?.charts || [];
  if (!charts.length) return '';
  return `<div class="sheet-charts-grid">${charts.map((ch, idx) => renderSingleChartCard(ch, idx)).join('')}</div>`;
}

function renderSingleChartCard(ch, idx) {
  const xRaw = readRange1D(ch.xRange);
  const series = (ch.yRanges || []).map((yr, sIdx) => ({
    label: ch.names?.[sIdx] || yr,
    color: CHART_PALETTE[sIdx % CHART_PALETTE.length],
    vals: readRange1D(yr).map(v => (typeof v === 'number' && Number.isFinite(v)) ? v : (Number.isFinite(Number(v)) && v !== '' ? Number(v) : 0)),
  }));

  const W = 420, H = 220, PAD_L = 44, PAD_R = 16, PAD_T = 16, PAD_B = 34;
  const pw = W - PAD_L - PAD_R, ph = H - PAD_T - PAD_B;
  let svgInner = '';

  if (ch.type === 'pie') {
    const vals = series[0]?.vals || [];
    const total = vals.reduce((a, b) => a + Math.max(0, b), 0);
    if (total <= 0) {
      svgInner = `<text x="${W / 2}" y="${H / 2}" text-anchor="middle" fill="#8b949e" font-size="12">No positive numeric data</text>`;
    } else {
      const cx = 110, cy = H / 2, rad = 76;
      let angle = -Math.PI / 2;
      vals.forEach((v, i) => {
        const val = Math.max(0, v);
        if (val <= 0) return;
        const slice = (val / total) * Math.PI * 2;
        const x1 = cx + rad * Math.cos(angle), y1 = cy + rad * Math.sin(angle);
        const x2 = cx + rad * Math.cos(angle + slice), y2 = cy + rad * Math.sin(angle + slice);
        const large = slice > Math.PI ? 1 : 0;
        const col = CHART_PALETTE[i % CHART_PALETTE.length];
        const lbl = String(xRaw[i] ?? `#${i + 1}`);
        const pct = ((val / total) * 100).toFixed(1);
        if (vals.filter(x => x > 0).length === 1) {
          svgInner += `<circle cx="${cx}" cy="${cy}" r="${rad}" fill="${col}"><title>${esc(lbl)}: ${val} (${pct}%)</title></circle>`;
        } else {
          svgInner += `<path d="M ${cx} ${cy} L ${x1.toFixed(1)} ${y1.toFixed(1)} A ${rad} ${rad} 0 ${large} 1 ${x2.toFixed(1)} ${y2.toFixed(1)} Z" fill="${col}" stroke="#0b1016" stroke-width="1.5"><title>${esc(lbl)}: ${val} (${pct}%)</title></path>`;
        }
        if (i < 8) {
          const ly = 28 + i * 21;
          svgInner += `<rect x="215" y="${ly - 9}" width="10" height="10" rx="2" fill="${col}" />`;
          svgInner += `<text x="231" y="${ly}" fill="#e6edf3" font-size="11">${esc(lbl.slice(0, 14))} (${pct}%)</text>`;
        }
        angle += slice;
      });
    }
  } else if (ch.type === 'xy') {
    const labels = ch.labelRange ? readRange1D(ch.labelRange) : [];
    const xs = xRaw.map(v => (typeof v === 'number' ? v : Number(v) || 0));
    const ys = series[0]?.vals || [];
    const n = Math.min(xs.length, ys.length);
    const minX = n ? Math.min(...xs.slice(0, n)) : 0, maxX = n ? Math.max(...xs.slice(0, n)) : 1;
    const minY = n ? Math.min(0, ...ys.slice(0, n)) : 0, maxY = n ? Math.max(...ys.slice(0, n)) : 1;
    const spanX = maxX - minX || 1, spanY = maxY - minY || 1;
    // Grid & axes
    for (let t = 0; t <= 4; t++) {
      const yy = PAD_T + ph - (t / 4) * ph;
      const yVal = minY + (t / 4) * spanY;
      svgInner += `<line x1="${PAD_L}" y1="${yy}" x2="${W - PAD_R}" y2="${yy}" stroke="#222d3a" />`;
      svgInner += `<text x="${PAD_L - 6}" y="${yy + 3}" text-anchor="end" fill="#8b949e" font-size="10">${Number(yVal.toFixed(1))}</text>`;
    }
    svgInner += `<line x1="${PAD_L}" y1="${PAD_T + ph}" x2="${W - PAD_R}" y2="${PAD_T + ph}" stroke="#3b495a" />`;
    svgInner += `<line x1="${PAD_L}" y1="${PAD_T}" x2="${PAD_L}" y2="${PAD_T + ph}" stroke="#3b495a" />`;
    for (let t = 0; t <= 4; t++) {
      const xx = PAD_L + (t / 4) * pw;
      const xVal = minX + (t / 4) * spanX;
      svgInner += `<text x="${xx}" y="${H - 12}" text-anchor="middle" fill="#8b949e" font-size="10">${Number(xVal.toFixed(1))}</text>`;
    }
    for (let i = 0; i < n; i++) {
      const px = PAD_L + ((xs[i] - minX) / spanX) * pw;
      const py = PAD_T + ph - ((ys[i] - minY) / spanY) * ph;
      const lbl = labels[i] != null && String(labels[i]).trim() !== '' ? String(labels[i]) : '';
      const col = lbl ? CHART_PALETTE[i % CHART_PALETTE.length] : CHART_PALETTE[0];
      svgInner += `<circle cx="${px.toFixed(1)}" cy="${py.toFixed(1)}" r="4.8" fill="${col}"><title>${lbl ? esc(lbl) + ': ' : ''}(${xs[i]}, ${ys[i]})</title></circle>`;
      if (lbl && n <= 12) {
        svgInner += `<text x="${(px + 6).toFixed(1)}" y="${(py - 5).toFixed(1)}" fill="#c9d1d9" font-size="9.5">${esc(lbl.slice(0, 12))}</text>`;
      }
    }
  } else {
    // Bar or Line
    const n = Math.max(xRaw.length, ...series.map(s => s.vals.length), 1);
    const allY = series.flatMap(s => s.vals);
    const minY = Math.min(0, ...allY), maxY = Math.max(1, ...allY);
    const spanY = maxY - minY || 1;
    for (let t = 0; t <= 4; t++) {
      const yy = PAD_T + ph - (t / 4) * ph;
      const yVal = minY + (t / 4) * spanY;
      svgInner += `<line x1="${PAD_L}" y1="${yy}" x2="${W - PAD_R}" y2="${yy}" stroke="#222d3a" />`;
      svgInner += `<text x="${PAD_L - 6}" y="${yy + 3}" text-anchor="end" fill="#8b949e" font-size="10">${Number(yVal.toFixed(1))}</text>`;
    }
    const baseZeroY = PAD_T + ph - ((0 - minY) / spanY) * ph;
    svgInner += `<line x1="${PAD_L}" y1="${baseZeroY}" x2="${W - PAD_R}" y2="${baseZeroY}" stroke="#4b5b6e" />`;
    const slotW = pw / n;
    for (let i = 0; i < n; i++) {
      const lx = PAD_L + (i + 0.5) * slotW;
      const lbl = String(xRaw[i] ?? (i + 1)).slice(0, 10);
      svgInner += `<text x="${lx.toFixed(1)}" y="${H - 12}" text-anchor="middle" fill="#8b949e" font-size="10">${esc(lbl)}</text>`;
    }
    if (ch.type === 'bar') {
      const groupW = slotW * 0.76;
      const barW = Math.max(4, groupW / Math.max(1, series.length));
      series.forEach((s, sIdx) => {
        for (let i = 0; i < n; i++) {
          const val = s.vals[i] ?? 0;
          const bx = PAD_L + i * slotW + (slotW - groupW) / 2 + sIdx * barW;
          const valY = PAD_T + ph - ((val - minY) / spanY) * ph;
          const topY = Math.min(valY, baseZeroY);
          const bh = Math.max(1, Math.abs(baseZeroY - valY));
          svgInner += `<rect x="${bx.toFixed(1)}" y="${topY.toFixed(1)}" width="${(barW - 1).toFixed(1)}" height="${bh.toFixed(1)}" rx="2" fill="${s.color}"><title>${esc(String(xRaw[i] ?? i + 1))}: ${val}</title></rect>`;
        }
      });
    } else {
      series.forEach(s => {
        const pts = [];
        for (let i = 0; i < n; i++) {
          const val = s.vals[i] ?? 0;
          const px = PAD_L + (i + 0.5) * slotW;
          const py = PAD_T + ph - ((val - minY) / spanY) * ph;
          pts.push(`${px.toFixed(1)},${py.toFixed(1)}`);
        }
        svgInner += `<polyline fill="none" stroke="${s.color}" stroke-width="2.2" points="${pts.join(' ')}" />`;
        for (let i = 0; i < n; i++) {
          const val = s.vals[i] ?? 0;
          const px = PAD_L + (i + 0.5) * slotW;
          const py = PAD_T + ph - ((val - minY) / spanY) * ph;
          svgInner += `<circle cx="${px.toFixed(1)}" cy="${py.toFixed(1)}" r="3.5" fill="${s.color}"><title>${esc(s.label)} · ${esc(String(xRaw[i] ?? i + 1))}: ${val}</title></circle>`;
        }
      });
    }
  }

  return `
    <div class="sheet-chart-card">
      <div class="row u-row-between">
        <b>${esc(ch.title)}</b>
        <div class="row">
          <span class="pill">${esc(ch.type.toUpperCase())}</span>
          <button class="sm danger" data-ui-click="[&quot;deleteSheetChart&quot;,${idx}]">×</button>
        </div>
      </div>
      ${ch.type==='line' ? `<div class="row-wrap">${series.map(s=>`<span><svg width="18" height="10"><rect y="3" width="16" height="4" fill="${s.color}"/></svg> ${esc(s.label)}</span>`).join('')}</div>` : ''}
      <svg viewBox="0 0 ${W} ${H}" class="u-sheet-svg">${svgInner}</svg>
    </div>`;
}

// Basic ODS interchange. Store ZIP members uncompressed so mimetype comes
// first and can be read directly. Accept both stored and deflated content.
const odsMime = 'application/vnd.oasis.opendocument.spreadsheet';
const odsNS = part => part==='of' ? 'urn:oasis:names:tc:opendocument:xmlns:of:1.2' : 'urn:oasis:names:tc:opendocument:xmlns:'+part+':1.0';
function odsCRC(bytes) {
  let c = -1;
  for (const b of bytes) {
    c ^= b;
    for (let i=0;i<8;i++) c = (c>>>1) ^ (c&1 ? 0xedb88320 : 0);
  }
  return ~c >>> 0;
}

function odsZip(entries) {
  const parts = [], directory = [], encoder = new TextEncoder();
  let offset = 0, size = 0;
  for (const [path,source] of entries) {
    const name = encoder.encode(path), data = encoder.encode(source);
    const local = new DataView(new ArrayBuffer(30)), central = new DataView(new ArrayBuffer(46));
    local.setUint32(0,0x04034b50,true);
    local.setUint16(4,20,true);
    local.setUint16(12,33,true);
    local.setUint32(14,odsCRC(data),true);
    local.setUint32(18,data.length,true);
    local.setUint32(22,data.length,true);
    local.setUint16(26,name.length,true);
    central.setUint32(0,0x02014b50,true);
    central.setUint16(4,20,true);
    new Uint8Array(central.buffer,6,26).set(new Uint8Array(local.buffer,4));
    central.setUint32(42,offset,true);
    parts.push(local,name,data);
    directory.push(central,name);
    offset += 30+name.length+data.length;
    size += 46+name.length;
  }
  const end = new DataView(new ArrayBuffer(22));
  end.setUint32(0,0x06054b50,true);
  end.setUint16(8,entries.length,true);
  end.setUint16(10,entries.length,true);
  end.setUint32(12,size,true);
  end.setUint32(16,offset,true);
  return new Blob([...parts,...directory,end],{type:odsMime});
}

async function odsContent(file) {
  if (file.size > 32*1024*1024) throw Error('ODS exceeds 32 MiB');
  const bytes = await file.arrayBuffer(), dv = new DataView(bytes);
  const u16 = i=>dv.getUint16(i,true), u32 = i=>dv.getUint32(i,true);
  let e = bytes.byteLength-22;
  while (e>=0 && u32(e)!==0x06054b50) e--;
  if (e<0) throw Error('Invalid ODS archive');
  const decoder = new TextDecoder('utf-8',{fatal:true});
  let p = u32(e+16);
  for (let i=0;i<u16(e+10);i++) {
    if (u32(p)!==0x02014b50) break;
    const name = decoder.decode(new Uint8Array(bytes,p+46,u16(p+28)));
    if (name === 'content.xml') {
      const at = u32(p+42), method = u16(p+10), len = u32(p+24);
      if (u32(at)!==0x04034b50 || u16(p+8)&1 || ![0,8].includes(method))
        throw Error('Unsupported or encrypted ODS');
      if (len>8*1024*1024) throw Error('Sheet XML exceeds 8 MiB');
      const data = new Uint8Array(bytes,at+30+u16(at+26)+u16(at+28),u32(p+20));
      let result = data;
      if (method===8) {
        const reader = new Blob([data]).stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader();
        result = new Uint8Array(len);
        let pos = 0;
        for (;;) {
          const {done,value} = await reader.read();
          if (done) break;
          if (pos+value.length>len) { await reader.cancel(); throw Error('Invalid ODS size'); }
          result.set(value,pos);
          pos += value.length;
        }
        if (pos!==len) throw Error('Incomplete ODS');
      }
      if (result.length!==len || odsCRC(result)!==u32(p+16)) throw Error('Damaged ODS');
      return decoder.decode(result);
    }
    p += 46+u16(p+28)+u16(p+30)+u16(p+32);
  }
  throw Error('Missing content.xml');
}

// Keep quoted strings intact when translating A1 references and separators.
const sheetRefPattern = /"(?:""|[^"])*"|(?<![\w.])(?:('(?:[^']|'')+'|[a-z_][\w.]*)!)?(\$?[a-z]{1,3}\$?\d+)(?:\s*:\s*(\$?[a-z]{1,3}\$?\d+))?(?![\w(])|,/gi;
function toOpenFormula(raw) {
  return 'of:'+raw.replace(sheetRefPattern,(full,name,a,b)=>{
    if (!a) return full===',' ? ';' : full;
    const prefix = name || '';
    return '['+prefix+'.'+a+(b ? ':'+prefix+'.'+b : '')+']';
  });
}

function fromOpenFormula(raw) {
  return raw.replace(/^\w+:/,'').replace(/"(?:""|[^"])*"|\[([^\]]+)\]|;/g,(full,ref)=>{
    if (!ref) return full===';' ? ',' : full;
    const ends = ref.split(':').map(s=>s.match(/^\$?(.*?)\.(\$?[a-z]{1,3}\$?\d+)$/i));
    if (ends.some(x=>!x) || ends.length>2 || (ends[1]?.[1] && ends[1][1]!==ends[0][1])) return full;
    return (ends[0][1] ? ends[0][1]+'!' : '')+ends.map(x=>x[2]).join(':');
  });
}

function makeOds() {
  const xml = s=>String(s).replace(/[\x00-\x08\x0b\x0c\x0e-\x1f]/g,'').replaceAll('&','&amp;')
    .replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');
  const tables = syncActiveTab().map(({name,grid})=>{
    const rows = grid.map((row,r)=>'<table:table-row>'+row.map((raw,c)=>{
      if (raw==='' || raw==null) return '<table:table-cell/>';
      const formula = String(raw).trim().startsWith('=');
      const val = evalCellRaw(r,c,grid,new Set());
      const numeric = Number.isFinite(val) && (formula || String(val)===String(raw));
      const text = numeric ? String(val) : formula ? formatSheetValue(val) : String(raw);
      const attrs = numeric ? 'office:value-type="float" office:value="'+val+'"' : 'office:value-type="string"';
      const f = formula ? ' table:formula="'+xml(toOpenFormula(String(raw).trim()))+'"' : '';
      return '<table:table-cell '+attrs+f+'><text:p>'+xml(text)
        .replace(/ +/g,m=>'<text:s text:c="'+m.length+'"/>').replace(/\n/g,'<text:line-break/>').replace(/\t/g,'<text:tab/>')+'</text:p></table:table-cell>';
    }).join('')+'</table:table-row>').join('');
    return '<table:table table:name="'+xml(name)+'"><table:table-column table:number-columns-repeated="'+grid[0].length+'"/>'+rows+'</table:table>';
  }).join('');
  const ns = ['office','table','text','of'].map(n=>'xmlns:'+n+'="'+odsNS(n)+'"').join(' ');
  const content = '<office:document-content '+ns+' office:version="1.2"><office:body><office:spreadsheet>'+tables+'</office:spreadsheet></office:body></office:document-content>';
  const manifest = '<manifest:manifest xmlns:manifest="'+odsNS('manifest')+'" manifest:version="1.2">'+
    '<manifest:file-entry manifest:full-path="/" manifest:media-type="'+odsMime+'"/>'+
    '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>';
  return odsZip([['mimetype',odsMime],['content.xml',content],['META-INF/manifest.xml',manifest]]);
}

function exportOds() {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(makeOds());
  a.download = state.sheetMeta.loadedPath.split('/').pop().replace(/\.sheet$/i,'')+'.ods';
  a.click();
  setTimeout(()=>URL.revokeObjectURL(a.href),1000);
}

async function parseOds(file) {
  const source = await odsContent(file);
  if (/<!DOCTYPE/i.test(source)) throw Error('Unsupported XML declaration');
  const doc = new DOMParser().parseFromString(source,'application/xml');
  if (doc.querySelector('parsererror')) throw Error('Invalid spreadsheet XML');
  const table = odsNS('table'), office = odsNS('office'), text = odsNS('text');
  const book = doc.getElementsByTagNameNS(office,'spreadsheet')[0];
  if (!book) throw Error('Missing spreadsheet');
  const sheets = [];
  let remaining = 50000, chars = 2000000;
  function count(node,key,ns=table) {
    const n = Number(node.getAttributeNS(ns,key) || 1);
    if (!Number.isSafeInteger(n) || n<1) throw Error('Invalid repeat count');
    return n;
  }
  function value(cell) {
    const formula = cell.getAttributeNS(table,'formula');
    if (formula) return fromOpenFormula(formula);
    for (const key of ['value','date-value','time-value','boolean-value']) {
      if (cell.hasAttributeNS(office,key)) return cell.getAttributeNS(office,key);
    }
    if (cell.hasAttributeNS(office,'string-value')) {
      const str = cell.getAttributeNS(office,'string-value');
      return str.trimStart().startsWith('=') ? "'"+str : str;
    }
    const lines = [...cell.getElementsByTagNameNS(text,'p')];
    for (const line of lines) {
      for (const el of [...line.getElementsByTagNameNS(text,'*')]) {
        if (el.localName==='s') {
          const n = count(el,'c',text);
          if (n>chars) throw Error('Too much text');
          chars-=n;
          el.replaceWith(' '.repeat(n));
        } else if (el.localName==='line-break') el.replaceWith('\n');
        else if (el.localName==='tab') el.replaceWith('\t');
      }
    }
    const str = lines.map(l=>l.textContent).join('\n');
    // A string beginning with "=" is data, not an executable formula.
    return str.trimStart().startsWith('=') ? "'"+str : str;
  }
  for (const tab of book.children) {
    if (tab.namespaceURI!==table || tab.localName!=='table') continue;
    const name = tab.getAttributeNS(table,'name') || 'Sheet'+(sheets.length+1);
    if (sheets.some(t=>t.name.toLowerCase()===name.toLowerCase())) throw Error('Duplicate sheet name');
    const rows = [];
    let y = 0, width = 1;
    for (const row of tab.getElementsByTagNameNS(table,'table-row')) {
      const copies = count(row,'number-rows-repeated');
      let x = 0;
      const cells = [];
      for (const cell of row.children) {
        if (cell.namespaceURI!==table || !['table-cell','covered-table-cell'].includes(cell.localName)) continue;
        const n = count(cell,'number-columns-repeated');
        const v = value(cell);
        if (v!=='') {
          width = Math.max(width,x+n);
          chars -= v.length*n*copies;
          if ((y+copies)*width>remaining || chars<0) throw Error('Workbook too large for this editor');
          for (let i=0;i<n;i++) cells[x+i]=v;
        }
        x+=n;
      }
      // LibreOffice can repeat empty rows/columns to the edge of the sheet.
      if (cells.length) for (let i=0;i<copies;i++) rows[y+i]=cells;
      y+=copies;
    }
    const height = Math.max(1,rows.length);
    if ((remaining-=height*width)<0 || sheets.length>=100) throw Error('Too many cells or tabs');
    const grid = Array.from({length:height},(_,r)=>Array.from({length:width},(_,c)=>rows[r]?.[c] ?? ''));
    sheets.push({...loadSheetPayload(''),name,grid});
  }
  if (!sheets.length) throw Error('No worksheets found');
  return sheets;
}

async function importOds(input) {
  const file = input.files[0], m = state.sheetMeta;
  if (!file) return;
  input.value = '';
  try {
    const sheets = await parseOds(file);
    if (m!==state.sheetMeta || !input.isConnected) return;
    if (!confirm('Replace all tabs with '+sheets.length+' imported sheet(s)? Basic import keeps values and supported formulas. Formatting and charts are omitted.')) return;
    pushSheetUndo();
    m.sheets = sheets;
    activateTab(0);
    switchSheet(0);
    toast('Imported '+file.name);
  } catch (e) { toast('Could not import ODS. '+e.message,true); }
}
