'use strict';

const { describe, it, beforeEach } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const SHEET_SRC = fs.readFileSync(path.join(__dirname, 'sheet.js'), 'utf8');

function emptyGrid(rows = 6, cols = 6) {
  return Array.from({ length: rows }, () => Array(cols).fill(''));
}

function createHarness(grid = emptyGrid(), styles = {}) {
  const clipboard = {
    text: '',
    failRead: false,
    async writeText(t) { this.text = String(t ?? ''); },
    async readText() {
      if (this.failRead) throw new Error('denied');
      return this.text;
    },
  };
  const context = {
    console,
    state: {
      sheetData: grid.map(row => row.slice()),
      sheetMeta: {
        loadedPath: 'test.sheet',
        colWidths: {},
        styles: JSON.parse(JSON.stringify(styles)),
        charts: [],
        freezeHeader: false,
        active: { r: 0, c: 0 },
        selection: { r1: 0, c1: 0, r2: 0, c2: 0, mode: 'cell' },
        dragMode: null,
        undoStack: [],
        redoStack: [],
        clipboardMatrix: null,
        clipboardPayload: null,
        acMatches: [],
        acIdx: 0,
      },
    },
    window: {
      markDocDirty() { context.dirty = true; },
    },
    document: {
      addEventListener() {},
      getElementById() { return null; },
      querySelector() { return null; },
      querySelectorAll() { return []; },
      createElement() { return { style: {}, classList: { contains() { return false; } } }; },
    },
    navigator: { clipboard },
    toast(msg) { context.toasts.push(String(msg)); },
    render() { context.renders += 1; },
    esc(s) { return String(s ?? ''); },
    dirty: false,
    renders: 0,
    toasts: [],
  };
  vm.createContext(context);
  vm.runInContext(SHEET_SRC, context);
  return context;
}

function select(ctx, r1, c1, r2 = r1, c2 = c1) {
  ctx.state.sheetMeta.selection = { r1, c1, r2, c2, mode: 'cell' };
  ctx.state.sheetMeta.active = { r: r1, c: c1 };
}

function plain(value) {
  return JSON.parse(JSON.stringify(value));
}

function gridSlice(ctx, r1, c1, r2, c2) {
  const out = [];
  for (let r = r1; r <= r2; r++) {
    const row = [];
    for (let c = c1; c <= c2; c++) row.push(ctx.state.sheetData[r]?.[c] ?? '');
    out.push(row);
  }
  return out;
}

describe('clipboard parsing', () => {
  let ctx;
  beforeEach(() => { ctx = createHarness(); });

  it('parses TSV including ragged rows and CRLF', () => {
    assert.deepEqual(plain(ctx.parseClipboardTable('a\tb\tc\r\nd\te\r\n')), [
      ['a', 'b', 'c'],
      ['d', 'e'],
    ]);
  });

  it('parses CSV tables when commas are consistent and tabs are absent', () => {
    assert.deepEqual(plain(ctx.parseClipboardTable('a,b,c\n1,2,3')), [
      ['a', 'b', 'c'],
      ['1', '2', '3'],
    ]);
    assert.deepEqual(plain(ctx.parseClipboardTable('"a,b",c\n"d""e",f')), [
      ['a,b', 'c'],
      ['d"e', 'f'],
    ]);
  });

  it('treats plain multiline text as a single column', () => {
    assert.deepEqual(plain(ctx.parseClipboardTable('alpha\nbeta\ngamma')), [
      ['alpha'],
      ['beta'],
      ['gamma'],
    ]);
  });

  it('keeps a single plain cell intact', () => {
    assert.deepEqual(plain(ctx.parseClipboardTable('hello')), [['hello']]);
  });
});

describe('matrix transpose helpers', () => {
  let ctx;
  beforeEach(() => { ctx = createHarness(); });

  it('transposes a single cell', () => {
    assert.deepEqual(plain(ctx.transposeMatrix([['x']])), [['x']]);
  });

  it('transposes a row into a column and a column into a row', () => {
    assert.deepEqual(plain(ctx.transposeMatrix([['a', 'b', 'c']])), [['a'], ['b'], ['c']]);
    assert.deepEqual(plain(ctx.transposeMatrix([['a'], ['b'], ['c']])), [['a', 'b', 'c']]);
  });

  it('transposes a rectangular 2D range', () => {
    assert.deepEqual(plain(ctx.transposeMatrix([
      ['a', 'b', 'c'],
      ['d', 'e', 'f'],
    ])), [
      ['a', 'd'],
      ['b', 'e'],
      ['c', 'f'],
    ]);
  });

  it('pads ragged rows before transposing', () => {
    assert.deepEqual(plain(ctx.transposeMatrix([
      ['a', 'b', 'c'],
      ['d', 'e'],
      ['f'],
    ])), [
      ['a', 'd', 'f'],
      ['b', 'e', ''],
      ['c', '', ''],
    ]);
  });
});

describe('formula adjustment for transposed paste', () => {
  let ctx;
  beforeEach(() => { ctx = createHarness(); });

  it('swaps relative offsets and leaves absolute refs unchanged', () => {
    // Formula in B2: =A1+B1+$A$1+$C2+D$3
    const next = ctx.adjustFormulaForTranspose('=A1+B1+$A$1+$C2+D$3', 1, 1, 1, 4);
    assert.equal(next, '=D1+D2+$A$1+$C3+F$3');
  });

  it('does not rewrite refs inside string literals', () => {
    assert.equal(
      ctx.adjustFormulaForTranspose('=CONCAT("A1",B1)', 1, 1, 4, 4),
      '=CONCAT("A1",D5)',
    );
  });

  it('emits #REF! when a transposed relative ref would leave the sheet', () => {
    assert.equal(ctx.adjustFormulaForTranspose('=A1', 0, 1, 0, 0), '=#REF!');
  });

  it('leaves non-formulas unchanged', () => {
    assert.equal(ctx.adjustFormulaForTranspose('A1', 0, 0, 2, 2), 'A1');
  });
});

describe('internal paste transposed', () => {
  let ctx;
  beforeEach(() => {
    ctx = createHarness([
      ['a', 'b', 'c', '', '', ''],
      ['d', 'e', 'f', '', '', ''],
      ['', '', '', '', '', ''],
      ['', '', '', '', '', ''],
      ['', '', '', '', '', ''],
      ['', '', '', '', '', ''],
    ], {
      A1: { bold: true },
      B2: { bg: '#142d1f' },
    });
  });

  it('pastes a 2D range with values, styles, selection, undo, and dirty sync', async () => {
    select(ctx, 0, 0, 1, 2);
    ctx.copySelectedCells();
    select(ctx, 3, 0);
    await ctx.pasteTransposedToSelection();

    assert.deepEqual(gridSlice(ctx, 3, 0, 5, 1), [
      ['a', 'd'],
      ['b', 'e'],
      ['c', 'f'],
    ]);
    assert.deepEqual(plain(ctx.state.sheetMeta.styles.A4), { bold: true });
    assert.deepEqual(plain(ctx.state.sheetMeta.styles.B5), { bg: '#142d1f' });
    assert.equal(ctx.state.sheetMeta.styles.A1.bold, true);
    assert.deepEqual(plain(ctx.state.sheetMeta.selection), { r1: 3, c1: 0, r2: 5, c2: 1, mode: 'cell' });
    assert.equal(ctx.dirty, true);
    assert.match(ctx.serializeSheetPayload(), /"A4":\{"bold":true\}/);

    ctx.sheetUndo();
    assert.deepEqual(gridSlice(ctx, 3, 0, 5, 1), [
      ['', ''],
      ['', ''],
      ['', ''],
    ]);
    assert.equal(ctx.state.sheetMeta.styles.A4, undefined);

    ctx.sheetRedo();
    assert.deepEqual(gridSlice(ctx, 3, 0, 5, 1), [
      ['a', 'd'],
      ['b', 'e'],
      ['c', 'f'],
    ]);
  });

  it('pastes a single cell', async () => {
    select(ctx, 0, 1);
    ctx.copySelectedCells();
    select(ctx, 4, 4);
    await ctx.pasteTransposedToSelection();
    assert.equal(ctx.state.sheetData[4][4], 'b');
    assert.deepEqual(plain(ctx.state.sheetMeta.selection), { r1: 4, c1: 4, r2: 4, c2: 4, mode: 'cell' });
  });

  it('turns a copied row into a column and a copied column into a row', async () => {
    select(ctx, 0, 0, 0, 2);
    ctx.copySelectedCells();
    select(ctx, 2, 4);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 2, 4, 4, 4), [['a'], ['b'], ['c']]);

    select(ctx, 0, 0, 1, 0);
    ctx.copySelectedCells();
    select(ctx, 5, 0);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 5, 0, 5, 1), [['a', 'd']]);
  });

  it('adjusts relative formulas after an internal transposed paste', async () => {
    ctx.state.sheetData[0][0] = '1';
    ctx.state.sheetData[0][1] = '2';
    ctx.state.sheetData[1][0] = '3';
    ctx.state.sheetData[1][1] = '=A1+B1+$A$1';
    select(ctx, 0, 0, 1, 1);
    ctx.copySelectedCells();
    select(ctx, 3, 3);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 3, 3, 4, 4), [
      ['1', '3'],
      ['2', '=D4+D5+$A$1'],
    ]);
  });

  it('expands the sheet when the transposed range exceeds current bounds', async () => {
    select(ctx, 0, 0, 1, 2);
    ctx.copySelectedCells();
    select(ctx, 5, 5);
    await ctx.pasteTransposedToSelection();
    assert.equal(ctx.state.sheetData.length, 8);
    assert.equal(ctx.state.sheetData[0].length, 7);
    assert.deepEqual(gridSlice(ctx, 5, 5, 7, 6), [
      ['a', 'd'],
      ['b', 'e'],
      ['c', 'f'],
    ]);
  });

  it('supports cut followed by transposed paste', async () => {
    select(ctx, 0, 0, 0, 2);
    ctx.cutSelectedCells();
    assert.deepEqual(gridSlice(ctx, 0, 0, 0, 2), [['', '', '']]);
    select(ctx, 2, 0);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 2, 0, 4, 0), [['a'], ['b'], ['c']]);
  });
});

describe('external clipboard paste transposed', () => {
  let ctx;
  beforeEach(() => { ctx = createHarness(); });

  it('pastes external TSV transposed', async () => {
    ctx.navigator.clipboard.text = '1\t2\t3\n4\t5\t6';
    select(ctx, 1, 1);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 1, 1, 3, 2), [
      ['1', '4'],
      ['2', '5'],
      ['3', '6'],
    ]);
    assert.deepEqual(plain(ctx.state.sheetMeta.selection), { r1: 1, c1: 1, r2: 3, c2: 2, mode: 'cell' });
  });

  it('pastes external CSV transposed', async () => {
    ctx.navigator.clipboard.text = 'x,y\nz,w';
    select(ctx, 0, 0);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 0, 0, 1, 1), [
      ['x', 'z'],
      ['y', 'w'],
    ]);
  });

  it('pastes plain-text lines as a transposed row', async () => {
    ctx.navigator.clipboard.text = 'north\nsouth\neast';
    select(ctx, 2, 1);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 2, 1, 2, 3), [['north', 'south', 'east']]);
  });

  it('pads ragged external rows before transposing', async () => {
    ctx.navigator.clipboard.text = 'a\tb\tc\nd\te\nf';
    select(ctx, 0, 0);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 0, 0, 2, 2), [
      ['a', 'd', 'f'],
      ['b', 'e', ''],
      ['c', '', ''],
    ]);
  });

  it('prefers newer external clipboard text over a stale internal copy', async () => {
    ctx.state.sheetData[0][0] = 'internal';
    select(ctx, 0, 0);
    ctx.copySelectedCells();
    ctx.navigator.clipboard.text = 'p\tq\nr\ts';
    select(ctx, 2, 2);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 2, 2, 3, 3), [
      ['p', 'r'],
      ['q', 's'],
    ]);
  });

  it('falls back to the internal clipboard when system read is denied', async () => {
    ctx.state.sheetData[0][0] = 'keep';
    ctx.state.sheetData[0][1] = 'me';
    select(ctx, 0, 0, 0, 1);
    ctx.copySelectedCells();
    ctx.navigator.clipboard.failRead = true;
    select(ctx, 3, 3);
    await ctx.pasteTransposedToSelection();
    assert.deepEqual(gridSlice(ctx, 3, 3, 4, 3), [['keep'], ['me']]);
  });

  it('does nothing harmful when the clipboard is empty', async () => {
    const before = JSON.stringify(ctx.state.sheetData);
    await ctx.pasteTransposedToSelection();
    assert.equal(JSON.stringify(ctx.state.sheetData), before);
    assert.equal(ctx.state.sheetMeta.undoStack.length, 0);
  });
});

describe('normal paste regression', () => {
  it('still pastes an internal range without transposing', async () => {
    const ctx = createHarness([
      ['a', 'b', ''],
      ['c', 'd', ''],
      ['', '', ''],
    ]);
    select(ctx, 0, 0, 1, 1);
    ctx.copySelectedCells();
    select(ctx, 2, 1);
    await ctx.pasteToSelection();
    assert.deepEqual(gridSlice(ctx, 2, 1, 3, 2), [
      ['a', 'b'],
      ['c', 'd'],
    ]);
  });
});
describe('workbook', () => {
  it('loads legacy grids, resolves qualified references and round trips sheet metadata', () => {
    const c = createHarness();
    c.ensureSheetState('book.sheet',JSON.stringify([['3','4'],['7','8'],['','']]));
    c.addSheet("Q1 O'Brien");
    c.commitCellValue(0,0,'=SUM(sheet1!A1:B2)');
    c.state.sheetMeta.styles.A1 = {bold:true};
    assert.equal(c.evalSheetCellDisplay(0,0,c.state.sheetData),'22');
    c.switchSheet(0);
    c.commitCellValue(0,1,"='Q1 O''Brien'!A1");
    assert.equal(c.evalSheetCellDisplay(0,1,c.state.sheetData),'#REF!');
    c.commitCellValue(0,1,'4');
    c.commitCellValue(2,0,"='Q1 O''Brien'!A1*2");
    const raw = c.serializeSheetPayload();
    c.ensureSheetState('new.sheet',raw);
    assert.equal(c.evalSheetCellDisplay(2,0,c.state.sheetData),'44');
    c.switchSheet(1);
    assert.equal(c.state.sheetMeta.styles.A1.bold,true);
    c.commitCellValue(0,1,'=Missing!A1');
    assert.equal(c.evalSheetCellDisplay(0,1,c.state.sheetData),'#REF!');
  });
  it('renames references across tabs without changing text, with undo and redo', () => {
    const c = createHarness();
    c.ensureSheetState('book.sheet','[["2"],["3"]]');
    c.addSheet('Totals');
    c.commitCellValue(0,0,'=SUM(sheet1!$A$1:A2)');
    c.commitCellValue(0,1,'="Sheet1!A1"&Sheet1!A1');
    c.commitCellValue(0,2,'Sheet1!A1');
    c.switchSheet(0);
    const depth = c.state.sheetMeta.undoStack.length;
    for (const bad of ['totals','   ','a:b','a!b']) assert.ok(c.renameSheet(bad));
    assert.equal(c.state.sheetMeta.undoStack.length,depth);
    c.renameSheet("Q1 O'Brien");
    const row = c.state.sheetMeta.sheets[1].grid[0];
    assert.equal(row[0],"=SUM('Q1 O''Brien'!$A$1:A2)");
    assert.equal(row[1],`="Sheet1!A1"&'Q1 O''Brien'!A1`);
    assert.equal(row[2],'Sheet1!A1');
    c.sheetUndo();
    assert.equal(c.state.sheetMeta.sheets[1].grid[0][0],'=SUM(sheet1!$A$1:A2)');
    c.sheetRedo();
    c.renameSheet('Sales');
    c.ensureSheetState('saved.sheet',c.serializeSheetPayload());
    c.switchSheet(1);
    assert.equal(c.state.sheetData[0][0],'=SUM(Sales!$A$1:A2)');
    assert.equal(c.evalSheetCellDisplay(0,0,c.state.sheetData),'5');
  });
  it('moves references when source rows change and undoes across tabs', () => {
    const c = createHarness();
    c.ensureSheetState('book.sheet','[["5"]]');
    c.addSheet('Report');
    c.commitCellValue(0,0,'=Sheet1!A1');
    c.switchSheet(0);
    c.insertRowsAt(0);
    c.switchSheet(1);
    assert.equal(c.state.sheetData[0][0],'=Sheet1!A2');
    c.sheetUndo();
    c.switchSheet(1);
    assert.equal(c.state.sheetData[0][0],'=Sheet1!A1');
  });
  it('refreshes clean workbooks while keeping the active tab and protects local edits', () => {
    const c = createHarness();
    c.ensureSheetState('book.sheet','[["1"]]');
    c.addSheet('Summary');
    const book = JSON.parse(c.serializeSheetPayload());
    book.sheets.unshift({name:'New',grid:[['3']]});
    c.state.docDirty = true;
    c.ensureSheetState('book.sheet',JSON.stringify(book),true);
    assert.equal(c.state.sheetMeta.sheets.length,2);
    c.state.docDirty = false;
    c.ensureSheetState('book.sheet',JSON.stringify(book),true);
    assert.equal(c.state.sheetMeta.index,2);
    assert.equal(c.state.sheetMeta.sheets[0].name,'New');
  });
  it('keeps sheet names, absolute addresses and quoted strings intact on fill', () => {
    const c = createHarness();
    assert.equal(c.moveFormulaRefs('=SUM(Q1!A1:$B$2)&"A1"',0,0,1,1,false),
      '=SUM(Q1!B2:$B$2)&"A1"');
  });
  it('renders labelled lines and converts OpenFormula ranges', () => {
    const c = createHarness([['a',1,2],['b',3,4]]);
    const chart = c.renderSingleChartCard({title:'Test',type:'line',xRange:'A1:A2',
      yRanges:['B1:B2','C1:C2'],names:['Costs','Sales']},0);
    assert.equal(chart.match(/<polyline/g).length,2);
    assert.match(chart,/Costs/);
    assert.match(chart,/Sales/);
    const f = "=SUM('New York'!A1:A2,$B$1)";
    assert.equal(c.fromOpenFormula(c.toOpenFormula(f)),f);
  });
});

it('evaluates shared dependencies once per pass and invalidates after edits', () => {
  const ctx = createHarness([['1'],...Array.from({length:15},(_,i)=>['=A'+(i+1)+'+A'+(i+1)])]);
  let calls=0;
  const original = ctx.computeCell;
  ctx.computeCell = (...args)=>{ calls++; return original(...args); };
  const value = ()=>ctx.evalCellRaw(15,0,ctx.state.sheetData,new Set());
  assert.equal(value(),32768);
  assert.equal(calls,16);
  ctx.state.sheetData[0][0]='3';
  assert.equal(value(),98304);
});
