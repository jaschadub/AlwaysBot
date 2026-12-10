// Resizing the face window. A corner handle shows with the buttons: with
// the chat closed it scales the whole face (it keeps its shape), with the
// chat open it gives the chat any width and height. Double-clicking the
// handle brings back the usual size, and Ctrl with the mouse wheel over the
// face makes it larger or smaller a step at a time. Rust keeps the sizes,
// the bounds and the screen in mind; this only measures the pointer.
//
// The window's top left corner stays where it is while its size changes,
// so the pointer is measured against it. While the face is dragged the page
// is not zoomed yet (Rust zooms it once the pointer is let go, which draws
// it afresh and sharp); until then the face is scaled as a picture and the
// window only grows to make room for it.

(() => {
  "use strict";

  function attach({ app, head, grips, call, invoke, expanded }) {
    let drag = null;
    // Whether the button is still down: the answer to the first question
    // can come after it is let go.
    let pressed = false;

    function begin(event) {
      if (event.button !== 0) return;
      event.preventDefault();
      event.stopPropagation();
      const from = { x: event.clientX, y: event.clientY };
      pressed = true;
      invoke("face_size")
        .then((now) => {
          if (!pressed) return;
          drag = {
            from,
            chat: expanded(),
            zoom: expanded() ? 1 : now.scale,
            window: now.window,
            box: { width: app.offsetWidth, height: app.offsetHeight },
            wanted: null,
            busy: false,
            next: null,
          };
          app.classList.add("resizing");
          if (!drag.chat) {
            // The page keeps its size while the window grows around it.
            app.style.width = `${drag.box.width}px`;
            app.style.height = `${drag.box.height}px`;
          }
        })
        .catch((error) => console.error("face_size", error));
    }

    // One request at a time; the newest place wins.
    function send(size, dragging) {
      if (drag.busy) {
        drag.next = { size, dragging };
        return;
      }
      drag.busy = true;
      const current = drag;
      invoke("resize_face", { width: size?.width ?? null, height: size?.height ?? null, dragging })
        .then((shown) => {
          if (dragging && !current.chat) {
            const scale = shown.width / current.window.width;
            app.style.transform = `scale(${scale})`;
          }
        })
        .catch((error) => console.error("resize_face", error))
        .finally(() => {
          current.busy = false;
          const next = current.next;
          current.next = null;
          if (next) send(next.size, next.dragging);
          else if (!dragging) finish(current);
        });
    }

    function finish(done) {
      if (drag !== done) return;
      drag = null;
      app.classList.remove("resizing");
      app.style.transform = "";
      app.style.width = "";
      app.style.height = "";
    }

    document.addEventListener("mousemove", (event) => {
      if (!drag) return;
      // Page units are window pixels divided by the zoom.
      const moved = {
        x: (event.clientX - drag.from.x) * drag.zoom,
        y: (event.clientY - drag.from.y) * drag.zoom,
      };
      if (!drag.wanted && Math.abs(moved.x) < 3 && Math.abs(moved.y) < 3) return;
      drag.wanted = {
        width: drag.window.width + moved.x,
        height: drag.window.height + moved.y,
      };
      send(drag.wanted, true);
    });

    document.addEventListener("mouseup", () => {
      pressed = false;
      if (!drag) return;
      // Let go without moving: the window takes back its own size.
      send(drag.wanted ?? drag.window, false);
    });

    for (const grip of grips) {
      grip.addEventListener("mousedown", begin);
      grip.addEventListener("dblclick", (event) => {
        event.preventDefault();
        event.stopPropagation();
        call("resize_face", { width: null, height: null, dragging: false });
      });
    }

    head.addEventListener(
      "wheel",
      (event) => {
        if (!event.ctrlKey || expanded() || drag) return;
        event.preventDefault();
        call("zoom_face", { steps: event.deltaY < 0 ? 1 : -1 });
      },
      { passive: false },
    );
  }

  window.AlwaysBotResize = { attach };
})();
