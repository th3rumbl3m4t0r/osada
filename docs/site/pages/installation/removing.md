# Removing

::: warning This deletes the data
The third line removes every file, the wiki, the accounts and the logs. Make a backup first if
you might want any of it.
:::

```
systemctl disable --now osada osada-web-agent osada-node osada-node-web-agent
rm -f /etc/systemd/system/osada{,-web-agent,-node,-node-web-agent}.service; systemctl daemon-reload
rm -rf /var/lib/osada /var/lib/osada-node /etc/osada
dnf remove osada osada-mail stalwart     # apt-get remove osada osada-mail stalwart
userdel osada; userdel osada-node
```

From a tarball: `rm /usr/local/bin/osada` instead of `dnf remove`.

Then close the ports `--firewall` opened: `firewall-cmd --permanent --remove-port=…`. With ufw,
`ufw status numbered` lists them, marked `osada`, and `ufw delete <number>` removes one.

A node of a bigger cluster: first take its roles away on its card in admin → nodes, so that what it
keeps moves to the other nodes.
