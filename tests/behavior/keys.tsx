// Keyed children keep their state when they move; unkeyed ones keep it by position.
// @test tapId:a tapId:a tapId:c expect:a:2 expect:b:0 expect:c:1 tapText:reverse expect:a:2 expect:c:1 expect:order=c,b,a
// @test tapId:b tapText:drop absent:b:1 expect:a:0 tapText:restore expect:b:0
// @test tapId:slot expect:slot=1 tapText:reverse expect:slot=1 tapText:drop expect:slot=0
import React, { useState } from 'react';
import { Pressable, Text, View } from 'react-native';

function Counter({ name }: { name: string }) {
  const [n, setN] = useState(0);
  return (
    <Pressable testID={name} onPress={() => setN(n + 1)}>
      <Text>{name}:{n}</Text>
    </Pressable>
  );
}

function Slot() {
  const [n, setN] = useState(0);
  return (
    <Pressable testID="slot" onPress={() => setN(n + 1)}>
      <Text>slot={n}</Text>
    </Pressable>
  );
}

export default function App() {
  const [names, setNames] = useState(['a', 'b', 'c']);
  return (
    <View>
      {names.map(n => (
        <Counter key={n} name={n} />
      ))}
      <Text>order={names.join()}</Text>
      {names.length === 3 ? <Slot /> : <View><Slot /></View>}
      <Pressable onPress={() => setNames([...names].reverse())}><Text>reverse</Text></Pressable>
      <Pressable onPress={() => setNames(names.filter(n => n !== 'b'))}><Text>drop</Text></Pressable>
      <Pressable onPress={() => setNames(['a', 'b', 'c'])}><Text>restore</Text></Pressable>
    </View>
  );
}
