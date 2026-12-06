# When osada is away

![Read only, from what this device kept](/img/offline.png)

When the first node cannot be reached (power, the internet line at home), osada still opens from
what your browser or phone kept: the folders you looked at, the files you opened, and the wiki. A
bar at the top says so, nothing can be changed, and what the device never opened is greyed out.

- Public links keep working for files the edges already handed out (the edges' `public-cache`).
- The edges keep answering osada's pages from their own copy and keep trying to reach home.
- When home answers again, the bar goes and everything works as before.

In a browser this works over https at the public address; a plain http address on a local network
cannot keep anything. The phone app keeps its copies either way.
