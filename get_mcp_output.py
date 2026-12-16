import json
import subprocess
import sys

proc = subprocess.Popen(
    ["./target/release/seam-mcp", "serve"],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
    cwd="/home/Astitva/Documents/Coding Projects/Github#1/seam-mcp"
)

init_req = {
    "jsonrpc": "2.0",
    "id": 1,
    "method": "initialize",
    "params": {
        "protocolVersion": "2024-11-05",
        "capabilities": {},
        "clientInfo": {"name": "test", "version": "1.0"}
    }
}
proc.stdin.write(json.dumps(init_req) + "\n")
proc.stdin.flush()
init_resp = proc.stdout.readline()
print("INIT:", init_resp.strip())

notif = {"jsonrpc": "2.0", "method": "notifications/initialized"}
proc.stdin.write(json.dumps(notif) + "\n")
proc.stdin.flush()

map_req = {
    "jsonrpc": "2.0",
    "id": 2,
    "method": "tools/call",
    "params": {"name": "seam_map", "arguments": {}}
}
proc.stdin.write(json.dumps(map_req) + "\n")
proc.stdin.flush()
map_resp = proc.stdout.readline()
print("MAP:", map_resp.strip())

trace_req = {
    "jsonrpc": "2.0",
    "id": 3,
    "method": "tools/call",
    "params": {"name": "trace_seam", "arguments": {"query": "/api/orders"}}
}
proc.stdin.write(json.dumps(trace_req) + "\n")
proc.stdin.flush()
trace_resp = proc.stdout.readline()
print("TRACE:", trace_resp.strip())

proc.terminate()