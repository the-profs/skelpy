// Mistakes made on purpose in the connection of a compiled page (crates/skelpy-front/js/connect.js), for what only a
// page of a browser does (docs/design/compiled.md, "The connection"). `scripts/connection.ts` makes each in the
// source the page reads and does again the thing it names, `said`: the thing must fail, or the things hold that rule
// no more.
//
// Each is a text of `connect.js` and what takes its place. A text that is not there exactly once is said too, so a
// rule that is written again keeps its mistake.

// The things of `scripts/connection.ts`, by their names.
const HELLO = 'a page says where it is, what its person reads, and that it is shown'
const HIDDENOPEN = 'a page that is hidden as it opens says so'
const HIDDEN = 'a page says when it is hidden, and when it is shown again'
const CALL = "a call is sent with an id of the window's own, and what it changes is drawn"
const REFUSAL = 'a call that is refused says why in the page'
const FAILS = 'a call that fails is said over the page, as a sentence'
const SENTENCES = 'the sentences are asked for a second after the first screen, in the language of the page'
const EARLY = 'a sentence said before the sentences came waits for them'
const TYPED = 'a call typed into an input is named by it'
const KEPT = 'what a window set is kept for the page loaded after it, once'
const LARGE = 'a value larger than a window keeps is not set'
const GO = 'go writes the address after the one before, and back goes back in the browser too'
const BROWSERBACK = "the browser's back asks the server for the screen it comes to"
const REFUSED = 'a back the server refuses writes the address left again'
const PART = 'a link to a part of the page is the same place'
const NOBACK = 'a back with no address before it in the browser writes the address where it is'
const LANDING = 'a page opened on a part of itself comes to it once its screen is drawn'
const LOADED = 'a page loaded again says the addresses before its own, of which it keeps the last'
const NOPLACE = 'what the browser kept that is no place of a window is not said'
const REOPEN = 'the socket is opened again when it closes, later each time, and the page says again where it is'
const LOSTCALL = 'a call made while the server is lost is made when it is back'
const HEARD = 'a window says which answers it heard a second after it heard one'
const AGAIN = 'a server that asks says where the page is again'
const UNREAD = 'a message that does not read is said in the console, and the page goes on'
const FOCUS = 'the program says where the focus goes'
const FILE = 'the program gives the person a file'
const SHOWN = 'a screen sent again where the window is keeps what is drawn, and a new version of it is drawn again with the focus where it was'
const ORDER = 'each message is taken in its order, also while the module of a screen is on its way'
const TELLGO = 'the program says where the window goes'
const NOTCOME = 'sentences that do not come leave the word, and are asked for again'
const LATE = 'the sentences of a language the page is no more in are not taken'
const TOOLARGE = 'a call whose message is more than the server reads fails in the page'
const IDS = "the ids of a window's calls are made of sixteen bytes the browser draws"
const ATONCE = 'what a person does is said at once, and not with the next thing the window says'
const NOSTORE = 'a browser that keeps nothing for a page opens it, and loads it again'
const OTHERS = "an address another wrote in the browser's history is asked of the server"
const REPLACE = 'a screen that takes the place of the one before is written over its address'
const PUTRIGHT = 'a back that comes to another address than the browser kept puts it right'
const NEWPLACE = 'a place the server says is new is written after the one before, also at the same address'
const ANEW = 'the same screen at another address is drawn anew'
const WENT = 'where a person went while the server is lost is asked when it is back'
const NOMODULE = 'a screen whose module does not come leaves the page taking what comes after'
const OPEN = 'the window is told which effects still wait to be delivered'
const EARLYSOCKET = 'a socket that opened before the module of the page came is heard from its start'
const ENTRIES = 'a set of the state that changes is sent as what changed of it, which the page reads'
const ROWS = 'the rows of a flow that change are sent as what changed of them, which the page reads'
const VERSION = 'a socket opened again says the version of the page in its address, as the first did'

export const mistakes = [
  // The places of a window, and the history of the browser.
  { what: 'a place kept with a depth that is no whole number is taken', from: 'entry && Number.isInteger(entry.depth) && Array.isArray(entry.trail)', to: 'entry && Array.isArray(entry.trail)', said: NOPLACE },
  { what: 'a place kept with a trail that is no list is taken', from: 'Number.isInteger(entry.depth) && Array.isArray(entry.trail)', to: 'Number.isInteger(entry.depth) && entry.trail', said: NOPLACE },
  { what: 'a trail that holds what is no address is taken', from: "whole && entry.trail.every((item) => typeof item === 'string') ? ", to: 'whole ? ', said: NOPLACE },
  { what: 'a place kept without its parts has none', from: '? { inside: 0, ...entry } : null', to: '? entry : null', said: LOADED },
  { what: 'a page loaded again starts its places anew', from: 'let at = kept(history.state) || { depth: 0, trail: [], inside: 0 }', to: 'let at = { depth: 0, trail: [], inside: 0 }', said: LOADED },
  { what: 'an address loses what follows it', from: 'const url = path === location.pathname ? path + location.search + location.hash : path', to: 'const url = path', said: GO },
  { what: 'the address of another screen keeps what followed the one before', from: 'const url = path === location.pathname ? path + location.search + location.hash : path', to: 'const url = path + location.search + location.hash', said: GO },
  { what: 'an address loses its part', from: 'path + location.search + location.hash : path', to: 'path + location.search : path', said: LANDING },
  { what: 'an address loses its question', from: 'path + location.search + location.hash : path', to: 'path + location.hash : path', said: GO },
  { what: 'a place written is not where the window is', from: '    at = next\n    const state', to: '    const state', said: GO },
  { what: 'what another keeps with an address is lost', from: "{ ...(typeof history.state === 'object' ? history.state : {}), skelpy: next }", to: '{ skelpy: next }', said: LOADED },
  { what: 'an address is never written after the one before', from: "if (push) history.pushState(state, '', url)\n    else history.replaceState(state, '', url)", to: "history.replaceState(state, '', url)", said: GO },
  { what: 'an address is always written after the one before', from: "if (push) history.pushState(state, '', url)\n    else history.replaceState(state, '', url)", to: "history.pushState(state, '', url)", said: REPLACE },
  { what: 'the trail holds every address there was', from: '[...at.trail, location.pathname].slice(-TRAIL_MOST)', to: '[...at.trail, location.pathname]', said: LOADED },
  { what: 'the trail keeps the first addresses, and not the last', from: '[...at.trail, location.pathname].slice(-TRAIL_MOST)', to: '[...at.trail, location.pathname].slice(0, TRAIL_MOST)', said: LOADED },
  { what: 'the trail ends with the address the window comes to', from: '[...at.trail, location.pathname]', to: '[...at.trail, path]', said: GO },
  { what: 'a screen further is as deep as the one before', from: '{ depth: at.depth + 1, trail, inside: 0 }', to: '{ depth: at.depth, trail, inside: 0 }', said: GO },
  { what: 'a screen opened from a part of the page is a part too', from: '{ depth: at.depth + 1, trail, inside: 0 }', to: '{ depth: at.depth + 1, trail, inside: at.inside }', said: PART },
  { what: 'a page opened fresh keeps nothing with its address', from: '  write(false, here, at)\n  return {', to: '  return {', said: HELLO },
  { what: 'a page says no addresses before its own', from: 'hello: () => [location.pathname, at.trail]', to: 'hello: () => [location.pathname, []]', said: LOADED },
  { what: 'a page says it is at the first screen', from: 'hello: () => [location.pathname, at.trail]', to: "hello: () => ['/', at.trail]", said: NOBACK },
  { what: 'where the server says the window is, is not kept', from: '      here = path\n', to: '', said: PART },
  { what: 'a place that is new at the address the browser is at is not written', from: "if (how === 'push') further(path)", to: "if (how === 'push' && path !== location.pathname) further(path)", said: NEWPLACE },
  { what: 'a back with nothing before it goes back in the browser', from: "else if (how === 'back' && at.depth > 0) {", to: "else if (how === 'back') {", said: NOBACK },
  { what: "a back of the window's own is asked of the server", from: '        ownBacks++\n', to: '', said: GO },
  { what: 'a back comes to a part of the screen it left', from: 'history.go(-(at.inside + 1))', to: 'history.go(-1)', said: PART },
  { what: 'a back with nothing before it writes an address after', from: "} else if (how === 'back') write(false, path,", to: "} else if (how === 'back') write(true, path,", said: NOBACK },
  { what: 'a back the server refused is written over the address', from: "      else if (how === 'restore') further(path)\n", to: '', said: REFUSED },
  { what: 'a screen that takes the place of another leaves its address', from: '      else if (path !== location.pathname) write(false, path, at)\n', to: '', said: REPLACE },
  { what: 'a part of a place the browser kept is counted again', from: 'if (!kept(history.state) && location.pathname === here) write(', to: 'if (location.pathname === here) write(', said: PART },
  { what: "an address that is not the window's is taken for a part of it", from: 'if (!kept(history.state) && location.pathname === here) write(', to: 'if (!kept(history.state)) write(', said: OTHERS },
  { what: 'each part is the first', from: '{ ...at, inside: at.inside + 1 }', to: '{ ...at, inside: 1 }', said: PART },
  { what: 'where the browser came to is not where the window is', from: '      const before = at\n      at = next\n', to: '      const before = at\n', said: BROWSERBACK },
  { what: "each move after a back of the window's own is one too", from: '        ownBacks--\n', to: '', said: GO },
  { what: 'a back that comes to another address leaves it', from: '        if (location.pathname !== here) write(false, here, next)\n', to: '', said: PUTRIGHT },
  { what: 'a move between the parts of a page is asked of the server', from: '      if (next.depth === before.depth && location.pathname === here) return null\n', to: '', said: PART },
  { what: 'a move to a place of the same address, further back, is not asked', from: 'if (next.depth === before.depth && location.pathname === here) return null', to: 'if (location.pathname === here) return null', said: BROWSERBACK },
  { what: 'a move to another address as deep is not asked', from: 'if (next.depth === before.depth && location.pathname === here) return null', to: 'if (next.depth === before.depth) return null', said: OTHERS },
  { what: 'forward is said as back, and back as forward', from: 'next.depth < before.depth]', to: 'next.depth > before.depth]', said: BROWSERBACK },
  { what: 'a move says the addresses before the place it left', from: 'return [location.pathname, next.trail,', to: 'return [location.pathname, before.trail,', said: GO },
  { what: 'a part of the page is not the same place as the browser moves', from: '    at.within()\n    const visit = at.moved()', to: '    const visit = at.moved()', said: PART },
  { what: 'a part the browser says only as a change of part is not kept', from: "  addEventListener('hashchange', () => at.within())\n", to: '', said: PART },
  { what: "what the browser's back and forward ask is said later", from: '      s.visit(...visit)\n      flush()', to: '      s.visit(...visit)', said: BROWSERBACK },
  { what: 'where the window arrived is not written', from: "else if (what === 'arrived') at.arrived(first, second)", to: "else if (what === 'arrived') void first", said: TELLGO },
  // What a page keeps for the one loaded after it.
  { what: 'what was kept for a page is given to each one after', from: '    sessionStorage.removeItem(KEPT_KEY)\n', to: '', said: KEPT },
  { what: 'a byte over 127 is kept as another', from: '(letter) => letter.charCodeAt(0))', to: '(letter) => letter.charCodeAt(0) & 127)', said: KEPT },
  { what: 'a browser that keeps nothing stops the page as it opens', from: '  } catch {\n    return new Uint8Array()\n  }', to: '  } catch (stop) {\n    throw stop\n  }', said: NOSTORE },
  { what: 'a browser that keeps nothing stops the page as it is loaded again', from: '  } catch {\n    // Nothing is kept.\n  }', to: '  } catch (stop) {\n    throw stop\n  }', said: NOSTORE },
  { what: 'a page loaded again is given nothing', from: "session(takeKept(), seed.join(''), rows, entries)", to: "session(new Uint8Array(), seed.join(''), rows, entries)", said: KEPT },
  { what: 'a session is given nothing to read a set with', from: "session(takeKept(), seed.join(''), rows, entries)", to: "session(takeKept(), seed.join(''), rows)", said: ENTRIES },
  { what: 'a session is given nothing to read rows with', from: "session(takeKept(), seed.join(''), rows, entries)", to: "session(takeKept(), seed.join(''), undefined, entries)", said: ROWS },
  { what: 'a session is given what reads rows and what reads a set the other way round', from: "session(takeKept(), seed.join(''), rows, entries)", to: "session(takeKept(), seed.join(''), entries, rows)", said: ROWS },
  { what: 'nothing is kept as the page is loaded again', from: '        keepFor(first)\n', to: '', said: KEPT },
  { what: 'the page the server asks to load again stays', from: 'return location.reload()', to: 'return', said: KEPT },
  // The ids of its calls, and the calls.
  { what: 'every window draws the same seed', from: '[...crypto.getRandomValues(new Uint8Array(16))]', to: '[...new Uint8Array(16)]', said: CALL },
  { what: 'a seed is of eight bytes', from: 'new Uint8Array(16)', to: 'new Uint8Array(8)', said: IDS },
  { what: 'a byte under sixteen is one letter of a seed', from: ".padStart(2, '0')", to: '', said: IDS },
  { what: 'a seed is written in tens', from: 'byte.toString(16)', to: 'byte.toString(10)', said: IDS },
  { what: 'each call typed into an input is named anew', from: 'if (input && !typed.has(input)) typed.set(', to: 'if (input) typed.set(', said: TYPED },
  { what: 'the first input is the one before the first', from: '`input-${++inputs}`', to: '`input-${inputs++}`', said: TYPED },
  { what: 'a call typed into an input is named by none', from: 'input ? typed.get(input) : undefined)', to: 'undefined)', said: TYPED },
  { what: 'a call whose message is more than the server reads is kept as one on its way, which fails it by its word', from: "      if (!call) return sentences().then(() => ({ failed: 'unavailable' }))\n", to: '', said: TOOLARGE },
  { what: 'a call is answered to no one', from: 'if (call) answers.get(call)?.(answer)', to: 'if (call) answers.get(call)', said: REFUSAL },
  { what: 'a call is sent to a socket that is not open', from: 'if (socket) socket.send(bytes)', to: 'socket.send(bytes)', said: LOSTCALL },
  { what: 'where the window goes is said with the next thing it says', from: '      s.go(name, args, within)\n      flush()', to: '      s.go(name, args, within)', said: ATONCE },
  { what: 'that the window goes back is said with the next thing it says', from: '      s.back()\n      flush()', to: '      s.back()', said: ATONCE },
  { what: 'a value set is said with the next thing the window says', from: '      s.assign(name, value)\n      flush()', to: '      s.assign(name, value)', said: ATONCE },
  { what: 'a value larger than a window keeps is set', from: '      if (!s.keepable(value)) {\n        console.error(`skelpy: ${name} is not set: it would hold more than a window keeps`)\n        return false\n      }\n', to: '', said: LARGE },
  { what: 'a value that is not set is shown as set', from: '        return false\n      }\n      s.assign', to: '        return true\n      }\n      s.assign', said: LARGE },
  { what: 'each value is said to be one the window does not set', from: '      flush()\n      return true\n    },', to: '      flush()\n      return false\n    },', said: LARGE },
  { what: 'no effect is said to wait for its messages', from: 'waits: (name) => s.open.has(name),', to: 'waits: () => false,', said: OPEN },
  { what: 'no effect is read again as its messages are delivered', from: 'if (other.length > 0) w.wake(other)', to: 'if (other.length > 0) void other', said: OPEN },
  { what: 'what waits is compared with what waited first', from: '      waits = s.open\n    }', to: '    }', said: OPEN },
  // The sentences Skelpy says of its own.
  { what: 'the sentences are those of the whole tag', from: "s.language.split('-')[0].toLowerCase()", to: 's.language.toLowerCase()', said: SENTENCES },
  { what: 'a tag written in capitals is no language', from: "s.language.split('-')[0].toLowerCase()", to: "s.language.split('-')[0]", said: SENTENCES },
  { what: 'a language that is no tag is an address', from: "/^[a-z]{2,8}$/.test(first) ? first : 'any'", to: "first || 'any'", said: SENTENCES },
  { what: "sentences that came late take the place of the page's", from: 'spoken === tag && (said = from)', to: '(said = from)', said: LATE },
  { what: 'an answer that is not the sentences is taken for them', from: '(got.ok ? got.json() : Promise.reject())', to: 'got.json()', said: NOTCOME },
  { what: 'sentences that did not come are not asked for again', from: '() => (spoken = null))', to: '() => {})', said: NOTCOME },
  { what: 'a word that has no sentence says nothing', from: 'said[word] || said.unavailable', to: 'said[word]', said: FAILS },
  { what: 'a word is said as it is', from: '(said ? said[word] || said.unavailable : word)', to: 'word', said: FAILS },
  { what: 'a language said before the sentences were asked for asks for them', from: 'if (spoken !== null) sentences()', to: 'sentences()', said: SENTENCES },
  { what: 'a new language keeps the sentences of the one before', from: '        if (spoken !== null) sentences()\n', to: '', said: SENTENCES },
  { what: 'the page does not say its language', from: '        document.documentElement.lang = first\n', to: '', said: SENTENCES },
  { what: 'the sentences are asked for with the first screen', from: 'if (!drawn) setTimeout(sentences, 1000)', to: 'if (!drawn) sentences()', said: SENTENCES },
  { what: 'a sentence is said before it came', from: "      if (answer && 'failed' in answer) await sentences()\n", to: '', said: EARLY },
  { what: 'a screen that does not open says nothing', from: "else if (what === 'stays') answered.push([null, { failed: 'page' }])", to: "else if (what === 'stays') answered.push()", said: EARLY },
  { what: "a failure of the window's own is not said", from: 'else w.say(sentence(answer.failed))', to: 'else sentence(answer.failed)', said: EARLY },
  // What the page does of a message of the server.
  { what: 'the page says no languages of its person', from: 's.opened(path, trail, [...navigator.languages])', to: 's.opened(path, trail, [])', said: HELLO },
  { what: 'a server that asks where the page is, is not answered', from: "      else if (what === 'again') hello()\n", to: '', said: AGAIN },
  { what: 'what the console is to say is not said', from: "else if (what === 'log') console[first](second)", to: "else if (what === 'log') void second", said: UNREAD },
  { what: 'what a message changed is not drawn', from: '} else if (changed) w.take(held(touched))', to: '}', said: CALL },
  { what: 'the module of a screen is asked for at an address of no version', from: '`${SCREENS}${whole}.${s.view}.js`', to: '`${SCREENS}${whole}.js`', said: SHOWN },
  { what: 'the screen that is drawn is drawn again where the window is', from: 'if (address === drawn && !s.arrived) w.show(held(s.env.keys()))\n      else {', to: '{', said: SHOWN },
  { what: 'the same screen at another address is the one that is drawn', from: 'if (address === drawn && !s.arrived)', to: 'if (address === drawn)', said: ANEW },
  { what: 'a screen is drawn as one the window did not come to', from: 'w.screen(module, [], held(s.env.keys()), s.arrived)', to: 'w.screen(module, [], held(s.env.keys()), false)', said: GO },
  { what: 'the focus is lost as a screen is drawn again', from: '        if (again) {\n          again.focus({ preventScroll: true })', to: '        if (again) {', said: SHOWN },
  { what: 'what was chosen of a text is lost as a screen is drawn again', from: '            if (chose) again.setSelectionRange(chose[0], chose[1])\n', to: '', said: SHOWN },
  { what: 'the screen that is drawn is not known', from: '      drawn = address\n', to: '', said: SHOWN },
  { what: 'a window that came to a screen comes to each one after', from: '      s.arrived = false\n', to: '', said: SHOWN },
  { what: 'the focus the program asks for is not given', from: 'if (focused !== null) boundTo(app, focused)?.focus()', to: 'if (focused !== null) boundTo(app, focused)', said: FOCUS },
  { what: 'the focus goes to the first control', from: 'if (control.$of === name) return control', to: 'return control', said: FOCUS },
  { what: 'a page opened on a part of itself stays at its top', from: "let landing = location.hash !== ''", to: 'let landing = false', said: LANDING },
  { what: 'a part is sought only by its name as the address writes it', from: 'document.getElementById(part) || document.getElementById(decoded)', to: 'document.getElementById(part)', said: LANDING },
  { what: 'a part is sought only by its name as the address reads', from: 'document.getElementById(part) || document.getElementById(decoded)', to: 'document.getElementById(decoded)', said: LANDING },
  { what: 'an address that does not decode stops the page', from: '        } catch {\n          // An address that does not decode names an element as it is written, or none.\n        }', to: '        } catch (stop) {\n          throw stop\n        }', said: LANDING },
  { what: 'each screen drawn comes to the part again', from: '        landing = false\n', to: '', said: LANDING },
  { what: 'the file has no name', from: '  link.download = name\n', to: '', said: FILE },
  { what: "the name and the text of a file are each other's", from: 'saveFile(first, second)', to: 'saveFile(second, first)', said: FILE },
  { what: 'the link of a file stays in the page', from: '  link.remove()\n', to: '', said: FILE },
  { what: 'the address of a file is kept', from: '  setTimeout(() => URL.revokeObjectURL(url), 0)\n', to: '', said: FILE },
  { what: 'the window says at once that it heard', from: "        }, 1000)\n      } else if (what === 'language')", to: "        }, 100)\n      } else if (what === 'language')", said: HEARD },
  { what: 'once it said that it heard, the window says so no more', from: '          hearing = 0\n', to: '', said: HEARD },
  { what: 'that the window heard is not said', from: '          s.sayHeard()\n          flush()\n        }, 1000)', to: '          flush()\n        }, 1000)', said: HEARD },
  { what: 'that the window heard is said with the next thing it says', from: '          s.sayHeard()\n          flush()\n        }, 1000)', to: '          s.sayHeard()\n        }, 1000)', said: HEARD },
  // The socket, and the order of what comes from it.
  { what: 'a message is taken before the one before it is done', from: 'ws.onmessage = (came) => then(() => received(new Uint8Array(came.data)))', to: 'ws.onmessage = (came) => received(new Uint8Array(came.data))', said: ORDER },
  { what: 'what goes wrong with one message stops all after it', from: 'last = last.then(work).catch((stop) => console.error(stop))', to: 'last = last.then(work)', said: NOMODULE },
  { what: 'a socket opened again gives its messages in another form', from: "    ws.binaryType = 'arraybuffer'\n", to: '', said: LOSTCALL },
  { what: 'the waits go on from the last after a socket opened', from: '        failures = 0\n', to: '', said: REOPEN },
  { what: 'a socket opened again says nothing', from: '        socket = ws\n        hello()', to: '        socket = ws', said: REOPEN },
  { what: 'a socket opened again does not say the version of its page', from: 'new WebSocket(live.url)', to: "new WebSocket(live.url.split('?')[0])", said: VERSION },
  { what: 'each wait is the first', from: '2 ** failures++', to: '2 ** failures', said: REOPEN },
  { what: 'the first wait is half of it', from: 'Math.min(200 * 2 **', to: 'Math.min(100 * 2 **', said: REOPEN },
  { what: 'the waits grow past five seconds', from: ', 5000)', to: ', 50000)', said: REOPEN },
  { what: 'nothing of a wait is left to chance', from: 'Math.round(wait + Math.random() * 200)', to: 'Math.round(wait)', said: REOPEN },
  { what: 'the session is not told that the socket closed', from: '        s.closed()\n', to: '', said: WENT },
  { what: 'what the socket was told before the module came is not heard', from: '  for (const came of live.came || []) live[`on${came.type}`](came)\n', to: '', said: EARLYSOCKET },
  { what: 'what the socket was told first is taken last', from: 'for (const came of live.came || [])', to: 'for (const came of [...(live.came || [])].reverse())', said: EARLYSOCKET },
  { what: 'a page says it is shown when it is hidden', from: 's.visible(!document.hidden)', to: 's.visible(document.hidden)', said: HELLO },
  { what: 'a page does not say when it is hidden', from: "  document.addEventListener('visibilitychange', seen)\n", to: '', said: HIDDEN },
  { what: 'a page hidden as it opens says it is shown', from: '  seen()\n  attach(live)', to: '  attach(live)', said: HIDDENOPEN },
  { what: 'that a page is hidden is said with the next thing it says', from: '    s.visible(!document.hidden)\n    flush()', to: '    s.visible(!document.hidden)', said: HIDDEN },
]
