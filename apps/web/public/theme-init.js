// 首帧前确定主题，避免闪烁
(function () {
  var t = null;
  try { t = localStorage.getItem('tp.theme'); } catch (e) {}
  if (t !== 'light' && t !== 'dark') t = matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  document.documentElement.dataset.theme = t;
})();
