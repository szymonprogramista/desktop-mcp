"""Qt test window: a long scrollable list of buttons and a dropdown."""

from PySide6.QtCore import QTimer
from PySide6.QtWidgets import (
    QApplication,
    QComboBox,
    QLabel,
    QPushButton,
    QScrollArea,
    QVBoxLayout,
    QWidget,
)

app = QApplication([])
window = QWidget()
window.setWindowTitle("ScrollQt")
layout = QVBoxLayout(window)
label = QLabel("empty")
layout.addWidget(label)
combo = QComboBox()
combo.addItems(["Alpha", "Beta"])
layout.addWidget(combo)
area = QScrollArea()
layout.addWidget(area)
content = QWidget()
rows = QVBoxLayout(content)
for i in range(1, 61):
    button = QPushButton(f"Item {i}.")
    button.setMinimumHeight(30)
    button.clicked.connect(lambda _=False, b=button: label.setText("Click " + b.text()))
    rows.addWidget(button)
area.setWidget(content)
window.resize(420, 400)
window.show()
QTimer.singleShot(60000, app.quit)
app.exec()
