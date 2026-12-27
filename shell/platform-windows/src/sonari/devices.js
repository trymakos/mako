// The microphone and the camera chosen in Sonari, for a page that asks for one and does not say
// which. `chosen` has their names; where there is none, or it is not plugged in, Windows' is had.
// `secret` is what Sonari alone knows, to tell the script that is there already of another choice;
// `live` says that this is a page that was open when it was made.
(secret, chosen, live) => {
  const own = globalThis.MediaDevices?.prototype;
  const [ask, list] = [own?.getUserMedia, own?.enumerateDevices];
  if (!ask || !list || !navigator.mediaDevices) return;
  if (live) {
    const said = ask.call(navigator.mediaDevices, secret, chosen);
    if (said === secret) return;
    // It was the engine's own, which knows nothing of this.
    said?.catch?.(() => {});
  }
  const kinds = {audio: 'audioinput', video: 'videoinput'};
  const parts = Object.keys(kinds);
  // The engine puts the numbers of a USB device after its name.
  const named = (label, name) => label === name || label.startsWith(name + ' (');
  // A page that has a list of its own says which one it wants, and gets that one.
  const open = (how) => how === true || (!!how && typeof how === 'object' && !how.deviceId && !how.groupId && !how.mandatory && !how.optional && ![].concat(how.advanced ?? []).some((one) => one?.deviceId || one?.groupId));
  const find = async (media, want) => {
    const all = await list.call(media);
    const found = {};
    let hidden = false;
    for (const part of want) {
      const those = all.filter((one) => one.kind === kinds[part]);
      const one = those.find((one) => !['', 'default', 'communications'].includes(one.deviceId) && named(one.label, chosen[part]));
      if (one) found[part] = one.deviceId;
      else hidden ||= those.length > 0 && those.every((one) => !one.label);
    }
    return {found, hidden};
  };
  const put = (how, found) => {
    const next = {...how};
    for (const part of Object.keys(found)) next[part] = {...(how[part] === true ? {} : how[part]), deviceId: {exact: found[part]}};
    return next;
  };
  // What says that the one chosen cannot do what the page wants, or is busy, and not that the page
  // may not have it.
  const unfit = ['OverconstrainedError', 'NotFoundError', 'NotReadableError', 'AbortError'];
  const get = async (media, how) => {
    const want = parts.filter((part) => chosen[part] && open(how?.[part]));
    if (!want.length) return ask.call(media, how);
    const first = await find(media, want);
    if (!first.hidden) {
      if (!Object.keys(first.found).length) return ask.call(media, how);
      try {
        return await ask.call(media, put(how, first.found));
      } catch (error) {
        if (!unfit.includes(error?.name)) throw error;
        return ask.call(media, how);
      }
    }
    // The names are told only to a page that was let in. Once it was, it gets the one chosen.
    const stream = await ask.call(media, how);
    try {
      const {found} = await find(media, want);
      const other = stream.getTracks().some((track) => found[track.kind] && track.getSettings().deviceId !== found[track.kind]);
      if (!other) return stream;
      const right = await ask.call(media, put(how, found));
      stream.getTracks().forEach((track) => track.stop());
      return right;
    } catch {
      return stream;
    }
  };
  own.getUserMedia = new Proxy(ask, {
    apply: (_, media, [how, next]) => {
      if (how !== secret) return get(media, how);
      chosen = next;
      return secret;
    },
  });
}
