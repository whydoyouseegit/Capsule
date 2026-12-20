import os
import sys
if os.environ["DATABASE_URL"].startswith("postgresql://"):
    sys.exit("Schema precondition failed")
