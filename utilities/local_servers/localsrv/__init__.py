"""Local Servers: list local web servers, open them, and start or stop pinned ones.

Everything here reads live OS state (listening sockets, processes). Nothing keeps its own
idea of what is running, so the list can never disagree with the machine.
"""
