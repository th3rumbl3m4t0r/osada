# Proxies: other programs behind osada

A **proxy** puts another web program behind osada's sign-in. Each is a module instance with a name
of its own; any number can exist. Admin → **proxies**:

- the program's address (where osada reaches it);
- **who has access**: accounts and groups, and how they got it;
- the tile on the start page ("another program, at <host>, in a tab of osada").

People with access open it from the start page, in a tab of osada. People without access never reach
the program: osada refuses them before the request goes on.

Programs that can do OpenID Connect themselves are better added as [apps](/admin/sign-in-for-apps):
they then know who signed in.
