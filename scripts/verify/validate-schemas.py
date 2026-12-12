#!/usr/bin/env python3
"""
Validate all JSON schemas in the schemas/ directory.
"""

import json
import sys
from pathlib import Path
from jsonschema import Draft202012Validator

SCHEMAS_DIR = Path('schemas')
GOLDEN_SCHEMAS_DIR = Path('tests/fixtures/golden/schemas')

def validate_schema(schema_path: Path) -> tuple[bool, str]:
    """Validate a single JSON schema file."""
    try:
        with open(schema_path, 'r') as f:
            schema = json.load(f)
    except json.JSONDecodeError as e:
        return False, f"Invalid JSON: {e}"
    
    try:
        Draft202012Validator.check_schema(schema)
    except Exception as e:
        return False, f"Invalid schema: {e}"
    
    return True, "OK"

def main():
    all_valid = True
    
    for schema_dir in [SCHEMAS_DIR, GOLDEN_SCHEMAS_DIR]:
        if not schema_dir.exists():
            print(f"WARNING: Schema directory not found: {schema_dir}")
            continue
        
        for schema_file in schema_dir.glob('*.json'):
            valid, msg = validate_schema(schema_file)
            status = "PASS" if valid else "FAIL"
            print(f"  {status}: {schema_file} - {msg}")
            if not valid:
                all_valid = False
    
    if not all_valid:
        print("\nSchema validation FAILED")
        sys.exit(1)
    
    print("\nAll schemas valid!")
    sys.exit(0)

if __name__ == '__main__':
    main()