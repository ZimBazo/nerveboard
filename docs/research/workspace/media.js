(() => {
  const formats = ['image/png', 'image/jpeg', 'image/webp'];
  const accept = formats.join(',');
  const photo = key => ['optic', 'prism'].includes(key) ? document.getElementById(key).href : file(key)?.data;
  const file = key => NB.state.media?.[key];

  function safeURL(text) {
    try {
      const url = new URL(text);
      if (['https:', 'http:'].includes(url.protocol) && !url.username && !url.password) return url.href;
    } catch { /* Leave the editor open for a correction. */ }
    return '';
  }

  async function imageData(source) {
    if (!formats.includes(source.type)) throw new Error('Выберите изображение PNG, JPEG или WebP.');
    let image;
    try { image = await createImageBitmap(source); }
    catch { throw new Error('Не удалось прочитать изображение.'); }
    const scale = Math.min(1, 1440 / Math.max(image.width, image.height));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(image.width * scale));
    canvas.height = Math.max(1, Math.round(image.height * scale));
    canvas.getContext('2d').drawImage(image, 0, 0);
    image.close();
    return { data: canvas.toDataURL('image/webp', .85), width: canvas.width, height: canvas.height };
  }

  function attachmentData(source) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve({ data: reader.result });
      reader.onerror = () => reject(new Error('Не удалось прочитать файл.'));
      reader.readAsDataURL(source.slice(0, source.size, 'application/octet-stream'));
    });
  }

  async function load(source, image) {
    if (!source) return;
    if (source.size > (image ? 12 * 1024 : 768) * 1024) {
      throw new Error(image ? 'Выберите изображение до 12 МБ.' : 'Выберите файл до 768 КБ.');
    }
    const entry = image ? await imageData(source) : await attachmentData(source);
    const media = NB.state.media ??= {};
    const existing = Object.keys(media).find(id => media[id].name === source.name && media[id].data === entry.data);
    if (existing) return existing;
    if (JSON.stringify(NB.state).length + entry.data.length > 2_100_000) {
      throw new Error('Недостаточно места в локальном хранилище. Выберите файл меньшего размера.');
    }
    const id = crypto.randomUUID();
    media[id] = { ...entry, name: source.name, size: source.size };
    return id;
  }

  function choose(image, complete, fail) {
    const input = document.createElement('input');
    input.type = 'file';
    if (image) input.accept = accept;
    input.onchange = async () => {
      try {
        const id = await load(input.files[0], image);
        if (id) complete(id);
      } catch (error) { fail(error.message); }
    };
    input.click();
  }

  function download(key) {
    const entry = file(key);
    if (!entry) return;
    const link = document.createElement('a');
    link.download = entry.name;
    link.href = entry.data;
    link.click();
  }

  window.NBMedia = { choose, load, download, photo, file, safeURL };
})();
