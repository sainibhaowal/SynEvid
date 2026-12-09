"""Python package fixture with C extension simulation."""

from typing import List, Optional
from dataclasses import dataclass

@dataclass
class User:
    id: str
    name: str
    email: str

def validate_user(user: dict) -> bool:
    """Validate user dictionary."""
    return (
        isinstance(user, dict) and
        'id' in user and
        'name' in user and
        'email' in user
    )

def format_user(user: dict) -> str:
    """Format user for display."""
    return f"{user.get('name', '')} ({user.get('email', '')})"

def create_user(id: str, name: str, email: str) -> dict:
    """Create a user dictionary."""
    return {"id": id, "name": name, "email": email}

class UserManager:
    """User management class."""
    
    def __init__(self):
        self.users: List[dict] = []
    
    def add_user(self, user: dict) -> bool:
        if not validate_user(user):
            return False
        self.users.append(user)
        return True
    
    def get_user(self, user_id: str) -> Optional[dict]:
        for user in self.users:
            if user.get('id') == user_id:
                return user
        return None
    
    def list_users(self) -> List[dict]:
        return self.users.copy()
    
    def remove_user(self, user_id: str) -> bool:
        for i, user in enumerate(self.users):
            if user.get('id') == user_id:
                self.users.pop(i)
                return True
        return False

# Simulated C extension functions
def _fast_hash(data: bytes) -> int:
    """Simulated C extension hash function."""
    return hash(data)

def fast_process(data: bytes) -> int:
    """Process data using simulated C extension."""
    return _fast_hash(data)

# Type hints for external tools
from typing import List, Optional