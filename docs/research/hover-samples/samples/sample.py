import os
import json
import numpy as np
from sklearn.datasets import make_moons


def google(a: int, b: str = "x") -> list[str]:
    """Join things, Google style.

    Args:
        a: How many times.
        b: What to repeat.

    Returns:
        The repeated strings.

    Raises:
        ValueError: If a is negative.

    Example:
        >>> google(2, "hi")
        ['hi', 'hi']
    """
    return [b] * a


def rest(path):
    """Read a file, reST style.

    :param path: Where the file is.
    :type path: str
    :returns: Its text.
    :rtype: str
    :raises OSError: When it can't be read.

    .. note:: Slow on network drives.
    """
    return open(path).read()


os.path.join("a", "b")
json.dumps({})
np.random.permutation(3)
make_moons(10)
google(1)
rest("x")
