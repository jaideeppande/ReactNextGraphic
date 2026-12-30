import React from 'react';
import { Text, View } from 'react-native';

function Card({ title }: { title: string }) {
  return <Text>{title}</Text>;
}
const A = () => <Card titel="x" />; // @error 7: titel
const B = () => <Card />; // @error 8: title
const C = () => <View style={{ backgroundColor: 'notacolor' }} />; // @error 9: notacolor
const D = () => <View style={{ flexDirection: 'sideways' }} />; // @error 10: sideways
const E = () => <View>bare</View>; // @error 11: <Text>
const F = () => <View onPress={() => {}} />; // @error 12: onPress
const G = () => <div />; // @error 13: div

export default function App() {
  return <View><A /><B /><C /><D /><E /><F /><G /></View>;
}
