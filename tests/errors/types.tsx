import React, { useState } from 'react';
import { FlatList, Text, View } from 'react-native';


function Card({ count }: { count?: number }) {
  return <FlatList />; // @error 6: FlatList
}
function assign(n: number) {
  const s: string = n; // @error 9: type number cannot be used as string
}
function setter() {
  const [n, setN] = useState(0);
  setN('1'); // @error 13: type string cannot be used as number
}
function unknown() {
  return nope + 1; // @error 16: nope
}
function property(p: { a: number }) {
  return p.b; // @error 19: 'b'
}
function noType(x) { // @error 21: type
  return x;
}
function mixed(b: boolean) {
  return b ? 1 : 'one'; // @error 25: string
}
function missingReturn(b: boolean): number {
  return b ? 1 : undefined;
}
function constant() {
  const x = 1;
  x = 2; // @error 32: const
}

export default function App() {
  return <View style={{ colour: 'red' }} />; // @error 36: colour
}
