import React, { useState } from 'react';
import { Text } from 'react-native';

function Conditional({ on }: { on: boolean }) {
  if (on) {
    const [n] = useState(0); // @error 6: useState
  }
  return <Text>x</Text>;
}
function evaluate() {
  eval('1'); // @error 11: eval
}
function network() {
  fetch('https://example.com'); // @error 14: networking
}
function guard() {
  try {} catch {} // @error 17: try
}

export default function App() {
  return <Text>x</Text>;
}
