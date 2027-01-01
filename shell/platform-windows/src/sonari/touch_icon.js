// The address of the large icon a page has: the largest it makes for a phone's home screen, else a
// large one of its own, else where such a one is by custom.
(() => {
  const side = (link) => Math.max(0, ...(link.getAttribute('sizes') || '').split(/\s+/).map((size) => parseInt(size, 10) || 0));
  const links = [...document.querySelectorAll('link[rel][href]')].slice(0, 80).filter((link) => link.href.startsWith('https:') && !/\.svg([?#]|$)/i.test(link.href));
  const is = (link, name) => link.rel.toLowerCase().split(/\s+/).some((rel) => rel === name || rel === `${name}-precomposed`);
  const largest = (list) => list.sort((a, b) => side(b) - side(a))[0];
  const best = largest(links.filter((link) => is(link, 'apple-touch-icon'))) || largest(links.filter((link) => is(link, 'icon') && side(link) >= 96));
  return best ? best.href : new URL('/apple-touch-icon.png', location.origin).href;
})()
