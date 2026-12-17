# Booking

Evening bookings for one restaurant. The host opens slots with a number of seats. A guest asks for a slot. The seats are held on the slot and the booking is confirmed. A guest can cancel, and can ask to be forgotten.

```sh
bun src/serve/cli.ts call open_slot projects/booking/booking.sky 19:00 4
bun src/serve/cli.ts call open_slot projects/booking/booking.sky 21:00 6
bun src/serve/cli.ts dev projects/booking/booking.sky
```

Open `http://localhost:4173` in two windows. Each window is one guest. Book in one, and the seats change in the other.

The program is the folder: `booking.sky` holds the data and the effects, and `Page.skyview` the screen, its template styled by `skelpy.css`, which `skelpy check --fix` wrote when it moved the screen from the nodes it was written with.

## What is in it

**A request is a crossing.** A booking is one row and the seats are another. An effect may not touch both, so `request` writes the booking and sends `take` to the slot. `take` holds the seats and sends `confirm` back. Each message has a key and an `else` that undoes it:

```
request  ->  take (slot)  ->  confirm (booking)
   else decline      else give_back
```

A slot with too few seats rejects `take`, and the booking becomes `Declined`. A booking that is gone when `confirm` arrives gives the seats back.

**A key names one intention.** The key of `take` is a fresh `Id`, made with `let attempt = Id.new()`. The guest's own `Id` would be wrong: the same guest booking again, with other arguments, would hit the first key of `take` and be declined.

**Personal data.** The name and the phone of a booking are `personal` and belong to the guest. `forget_me` clears them in the log, in the state, and in the window of the guest, and the seats stay taken. A guest's window holds only that guest's booking: `flow mine ... where id == caller`.

**A replica.** `set_deposit` changes the deposit. `quoted` is a replica that guests read, and it moves only when the host runs `publish_deposit`.

**The host.** `open_slot`, `set_deposit`, and `publish_deposit` are `allow caller == operator`. The tests call them with `as operator`.

## Checks

```sh
bun src/serve/cli.ts test projects/booking/booking.sky
node projects/booking/browser.ts
```

The browser check opens two windows, books in one, is refused in the other, cancels, and forgets. It checks that the seats follow in both windows, that the second guest never receives the first one's name or phone, and that the console stays clean. It needs Playwright with Chromium and skips itself without it.

## What writing it turned up

This project is a record of what a program that is not a test exposed. Each of these has a fix and a test in the repository, listed in the [changelog](../../CHANGELOG.md):

- A window did not receive the seats that `take` changed. It received only the last commit of the chain.
- `forget` did not reach the window of the person who asked. The name stayed on the screen until a reload.
- An effect that calls a `pure` compiled and failed when it ran.
- A screen `local` named like a hidden field was refused.
- A test could not call an effect that is for the operator, and `skelpy call` could not pass arguments.
- A tag before a block, `if state == Paid {`, was read as a record.

- The key of a crossing was shared by every effect, so `take` and `confirm` with the same key value collided and `confirm` ran its `else`. A key is now scoped to the effect it calls.
