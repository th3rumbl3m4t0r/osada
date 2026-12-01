/* The pages of a PDF (Round 31): the ready-made view of an office document (the LibreOffice that
   saved it made it, src/osada1/renditions.rs). PDF.js (Mozilla, Apache 2.0, pdfjs-LICENSE) draws
   them: each page as it comes into sight, sharp at the screen's resolution, its text selectable. */
part('pdfview', () => {
  let lib = null;
  async function pdfjs() {
    if (!lib) {
      const L = await import(assetUrl('pdf.min.mjs'));
      L.GlobalWorkerOptions.workerSrc = assetUrl('pdf.worker.min.mjs');
      lib = L;
    }
    return lib;
  }

  class PdfView {
    /* `bytes`: the PDF; opts.onDrawn(n, el): page n was drawn into el (Round 32: the comments'
       marks go on it) */
    constructor(host, bytes, opts) {
      this.host = host;
      this.opts = opts || {};
      this.gone = false;
      this.pages = [];
      this.ready = this.open(bytes);
    }

    async open(bytes) {
      const L = await pdfjs();
      if (this.gone) return;
      this.task = L.getDocument({ data: bytes, isEvalSupported: false, enableXfa: false });
      const pdf = this.pdf = await this.task.promise;
      if (this.gone) return;
      const box = this.box = h('div', { class: 'pdf-pages' });
      clear(this.host).appendChild(box);
      const one = (await pdf.getPage(1)).getViewport({ scale: 1 });
      for (let n = 1; n <= pdf.numPages; n++) {
        const el = h('div', { class: 'pdf-page' });
        el.dataset.n = String(n);
        box.appendChild(el);
        this.pages.push({ el, n, size: n === 1 ? one : null, drawn: 0, drawing: null });
      }
      this.base = one;
      this.layout();
      this.io = new IntersectionObserver(es => es.forEach(e => { if (e.isIntersecting) this.draw(+e.target.dataset.n); }), { root: box, rootMargin: '800px 0px' });
      this.pages.forEach(p => this.io.observe(p.el));
      let w = box.clientWidth;
      this.ro = new ResizeObserver(() => {
        if (Math.abs(box.clientWidth - w) < 16) return;
        w = box.clientWidth;
        this.layout();
        this.pages.forEach(p => { p.drawn = 0; });
        this.pages.filter(p => this.near(p.el)).forEach(p => this.draw(p.n));
      });
      this.ro.observe(box);
    }

    /* the scale that fits a page of `size` into the width there is (at most 1.5 × its size) */
    scaleOf(size) { return Math.min(1.5, Math.max(0.2, (this.box.clientWidth - 32) / size.width)); }

    layout() {
      for (const p of this.pages) {
        const size = p.size || this.base, s = this.scaleOf(size);
        p.el.style.width = Math.floor(size.width * s) + 'px';
        p.el.style.height = Math.floor(size.height * s) + 'px';
      }
    }

    near(el) {
      const a = el.getBoundingClientRect(), b = this.box.getBoundingClientRect();
      return a.bottom > b.top - 800 && a.top < b.bottom + 800;
    }

    async draw(n) {
      const p = this.pages[n - 1];
      if (!p || this.gone) return;
      const want = this.box.clientWidth;
      if (p.drawn === want || p.drawing) return;
      p.drawing = (async () => {
        const L = await pdfjs();
        const page = await this.pdf.getPage(n);
        if (this.gone) return;
        p.size = page.getViewport({ scale: 1 });
        const s = this.scaleOf(p.size), vp = page.getViewport({ scale: s });
        const dpr = Math.min(window.devicePixelRatio || 1, 3);
        const canvas = h('canvas', { width: Math.floor(vp.width * dpr), height: Math.floor(vp.height * dpr) });
        p.el.style.width = Math.floor(vp.width) + 'px';
        p.el.style.height = Math.floor(vp.height) + 'px';
        p.el.style.setProperty('--scale-factor', String(s));
        p.el.style.setProperty('--total-scale-factor', String(s));
        await page.render({ canvas, canvasContext: canvas.getContext('2d'), viewport: vp, transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : null }).promise;
        if (this.gone) return;
        const text = h('div', { class: 'textLayer' });
        p.el.replaceChildren(canvas, text);
        try { await new L.TextLayer({ textContentSource: page.streamTextContent(), container: text, viewport: vp }).render(); } catch (e) { /* the picture is there */ }
        p.drawn = want;
        if (this.opts.onDrawn) { try { this.opts.onDrawn(n, p.el); } catch (e) { console.warn('pdf: marks', e); } }
      })().catch(e => { console.warn('pdf: page', n, e); }).finally(() => { p.drawing = null; });
      return p.drawing;
    }

    destroy() {
      this.gone = true;
      if (this.io) this.io.disconnect();
      if (this.ro) this.ro.disconnect();
      if (this.task) this.task.destroy();
    }
  }

  return { PdfView };
});
