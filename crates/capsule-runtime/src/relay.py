"""Capsule loopback relay. No client-controlled upstream address."""
import asyncio
import sys

async def copy(source, target):
    try:
        while chunk := await source.read(65536):
            target.write(chunk)
            await target.drain()
        if target.can_write_eof():
            target.write_eof()
    except (OSError, RuntimeError):
        target.close()

async def relay(reader, writer):
    remote = None
    try:
        upstream, remote = await asyncio.wait_for(
            asyncio.open_connection(sys.argv[1], int(sys.argv[2])), timeout=3
        )
        await asyncio.gather(copy(reader, remote), copy(upstream, writer))
    except (TimeoutError, OSError):
        pass
    finally:
        if remote:
            remote.close()
        writer.close()

async def main():
    server = await asyncio.start_server(relay, "0.0.0.0", 8080)
    async with server:
        await server.serve_forever()

asyncio.run(main())
